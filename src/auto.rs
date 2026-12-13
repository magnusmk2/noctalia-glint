//! Auto mode: find the moving picture (a video or game) on the display.
//!
//! Frames arrive about twice a second, point-sampled down to roughly 1280x720. A pixel
//! counts as moving if it changed in the last WINDOW frames (~8 s). Per 16 px block:
//! picture = moving and not text-like, or nearly every pixel changed (scrolling text only
//! changes its glyph pixels). The video is the rectangle of blocks with the largest
//! sum of +1 picture / -1 other / -1 more for text, and each edge is then snapped to
//! where the motion stops. Validated in bench/regions: 97 % of screens within IoU 0.9.
//!
//! Motion alone misses the still parts of a video (a dark sky, a static set), so each
//! frame is also checked for a scene change: when most of a rectangle changes at once
//! (a cut, a pan) that rectangle is the whole pane. A pane seen twice in the last
//! ~2 minutes that holds the moving box replaces it. [`Sticky`] then grows the applied
//! box quickly and shrinks it only after the `redetect` time (30 s by default), so calm
//! scenes do not shrink it; with nothing moving for that long it goes back to the whole
//! display.

use crate::color::{FrameView, Rect};

const B: usize = 16;
/// Pixels of analysis frame: about 1280 x 720 whatever the display.
const AREA: f32 = 1280.0 * 720.0;
/// Frames a change counts for (~8 s at 2 Hz).
const WINDOW: u32 = 16;
/// Smallest result, in blocks (about 1 % of the display).
const MIN_BLOCKS: f32 = 36.0;
/// Frames a scene-change pane is remembered for (~2 min).
const PANE_MEMORY: u32 = 240;

#[derive(Default)]
pub struct Auto {
    w: usize,
    h: usize,
    /// (display w, h, transform) the analysis grid was built for.
    key: (u32, u32, u32),
    prev: Vec<[u8; 3]>,
    cur: Vec<[u8; 3]>,
    /// Frame number (from 1) of each pixel's last change; 0 = never.
    changed: Vec<u32>,
    frame: u32,
    /// This frame's changed pixels.
    diff: Vec<bool>,
    /// Recent scene-change panes (pixel boxes) and the frame each was seen on.
    panes: Vec<([usize; 4], u32)>,
}

impl Auto {
    /// Add a full-display frame.
    pub fn feed(&mut self, view: &FrameView) {
        let (lw, lh) = view.logical_size();
        let key = (lw, lh, view.transform);
        if key != self.key {
            let scale = ((lw as f32 * lh as f32) / AREA).sqrt().max(1.0);
            self.w = ((lw as f32 / scale) as usize / B * B).max(B);
            self.h = ((lh as f32 / scale) as usize / B * B).max(B);
            self.key = key;
            self.prev.clear();
            self.changed = vec![0; self.w * self.h];
            self.diff = vec![false; self.w * self.h];
            self.panes.clear();
            self.frame = 0;
        }
        let (sx, sy) = (lw as f32 / self.w as f32, lh as f32 / self.h as f32);
        let xs: Vec<u32> = (0..self.w).map(|x| ((x as f32 + 0.5) * sx) as u32).collect();
        std::mem::swap(&mut self.prev, &mut self.cur);
        self.cur.clear();
        for y in 0..self.h {
            let ly = ((y as f32 + 0.5) * sy) as u32;
            self.cur.extend(xs.iter().map(|&lx| {
                let (bx, by) = view.to_buffer(lx.min(lw - 1), ly.min(lh - 1));
                view.rgb8(bx, by)
            }));
        }
        self.compare();
    }

    /// Count the new frame in `cur` against `prev`.
    fn compare(&mut self) {
        self.frame += 1;
        if self.prev.len() == self.cur.len() {
            let mut count = 0;
            for (((c, p), n), d) in self.cur.iter().zip(&self.prev).zip(self.changed.iter_mut()).zip(self.diff.iter_mut()) {
                *d = luma_diff(*c, *p) > 10;
                if *d {
                    *n = self.frame;
                    count += 1;
                }
            }
            let frame = self.frame;
            self.panes.retain(|&(_, f)| frame - f < PANE_MEMORY);
            if count * 20 >= self.diff.len()
                && let Some(b) = changed_pane(&self.diff, self.w, self.h)
            {
                if self.panes.len() >= 32 {
                    self.panes.remove(0);
                }
                self.panes.push((b, frame));
            }
        }
    }

    /// Frames seen since the display (or its size) last changed.
    pub fn frames(&self) -> u32 {
        self.frame
    }

    /// The moving picture, normalised to the display; None when nothing is moving.
    pub fn find(&self) -> Option<Rect> {
        if self.frame < 2 {
            return None;
        }
        let moving: Vec<bool> = self.changed.iter().map(|&c| c != 0 && self.frame - c < WINDOW).collect();
        let found = find_in(&self.cur, self.w, self.h, &moving)?;
        let (w, h) = (self.w as f32, self.h as f32);
        let rect = |[x0, y0, x1, y1]: [usize; 4]| Rect::new(x0 as f32 / w, y0 as f32 / h, x1 as f32 / w, y1 as f32 / h);
        let m = rect(found);
        // The largest pane seen at least twice that holds the moving box and is not text.
        let pane = self
            .panes
            .iter()
            .map(|&(b, _)| rect(b))
            .filter(|p| m.inside(*p) >= 0.8 && p.w() * p.h() > m.w() * m.h())
            .filter(|p| self.panes.iter().filter(|&&(q, _)| rect(q).iou(*p) >= 0.9).count() >= 2)
            .filter(|p| !self.mostly_text(*p, m))
            .max_by(|a, b| (a.w() * a.h()).total_cmp(&(b.w() * b.h())));
        Some(pane.map_or(m, |p| Rect::union(p, m)))
    }

    /// More than a fifth of the blocks of `pane` outside `moving` look like text now: a
    /// scrolled page, not a video.
    fn mostly_text(&self, pane: Rect, moving: Rect) -> bool {
        let (bw, bh) = (self.w / B, self.h / B);
        let mut seen = vec![0u32; 1 << 15];
        let (mut text, mut all) = (0, 0);
        for by in 0..bh {
            for bx in 0..bw {
                let (cx, cy) = ((bx as f32 + 0.5) / bw as f32, (by as f32 + 0.5) / bh as f32);
                let within = |r: Rect| (r.x0..r.x1).contains(&cx) && (r.y0..r.y1).contains(&cy);
                if within(pane) && !within(moving) {
                    all += 1;
                    let stamp = (by * bw + bx + 1) as u32;
                    let (colours, lo, hi) = block_colours(&self.cur, self.w, bx, by, &mut seen, stamp);
                    text += (colours <= 40 && hi - lo > 60) as u32;
                }
            }
        }
        text * 5 > all
    }
}

/// The rectangle of blocks that more than half changed this frame, edges snapped to the
/// changed pixels; None when no such rectangle is large enough.
fn changed_pane(diff: &[bool], w: usize, h: usize) -> Option<[usize; 4]> {
    let (bw, bh) = (w / B, h / B);
    let mut weight = vec![0f32; bw * bh];
    for by in 0..bh {
        for bx in 0..bw {
            let n: usize = (by * B..(by + 1) * B).map(|y| diff[y * w + bx * B..y * w + (bx + 1) * B].iter().filter(|&&d| d).count()).sum();
            weight[by * bw + bx] = if n * 2 > B * B { 1.0 } else { -1.0 };
        }
    }
    let (score, [x0, y0, x1, y1]) = max_rect(&weight, bw, bh)?;
    (score >= MIN_BLOCKS).then(|| snap([x0 * B, y0 * B, x1 * B, y1 * B], diff, w, h))
}

/// Distinct 15-bit colours, darkest and lightest grey of one block.
fn block_colours(rgb: &[[u8; 3]], w: usize, bx: usize, by: usize, seen: &mut [u32], stamp: u32) -> (u32, u8, u8) {
    let (mut colours, mut lo, mut hi) = (0u32, 255u8, 0u8);
    for y in by * B..(by + 1) * B {
        for &[r, g, b] in &rgb[y * w + bx * B..y * w + (bx + 1) * B] {
            let q = ((r as usize >> 3) << 10) | ((g as usize >> 3) << 5) | (b as usize >> 3);
            if seen[q] != stamp {
                seen[q] = stamp;
                colours += 1;
            }
            let grey = ((r as u16 + g as u16 + b as u16) / 3) as u8;
            (lo, hi) = (lo.min(grey), hi.max(grey));
        }
    }
    (colours, lo, hi)
}

/// The box actually used: a new box (or one that grows or moves) applies once two looks in
/// a row agree; one inside the current box (a calm scene) only after `hold` looks, and
/// `hold` looks with nothing moving drop the box (None: the whole display).
#[derive(Default)]
pub struct Sticky {
    current: Option<Rect>,
    pending: Option<(Rect, u32)>,
    still: u32,
}

impl Sticky {
    pub fn current(&self) -> Option<Rect> {
        self.current
    }

    pub fn offer(&mut self, found: Option<Rect>, hold: u32) {
        let Some(found) = found else {
            self.still += 1;
            if self.still >= hold {
                (self.current, self.pending) = (None, None);
            }
            return;
        };
        self.still = 0;
        let Some(cur) = self.current else {
            return self.wait(found, 2);
        };
        if found.iou(cur) >= 0.9 {
            self.pending = None;
        } else if found.inside(cur) >= 0.95 {
            self.wait(found, hold);
        } else {
            self.wait(found, 2);
        }
    }

    fn wait(&mut self, found: Rect, looks: u32) {
        let n = match self.pending {
            Some((p, n)) if p.iou(found) >= 0.9 => n + 1,
            _ => 1,
        };
        if n >= looks {
            (self.current, self.pending) = (Some(found), None);
        } else {
            self.pending = Some((found, n));
        }
    }
}

/// Grey of the per-channel absolute difference, as PIL's RGB -> L conversion.
fn luma_diff(a: [u8; 3], b: [u8; 3]) -> u32 {
    let d = |i: usize| a[i].abs_diff(b[i]) as u32;
    (299 * d(0) + 587 * d(1) + 114 * d(2)) / 1000
}

/// The search on one frame (`rgb`, w x h) and its motion mask; pixel box x0, y0, x1, y1.
pub fn find_in(rgb: &[[u8; 3]], w: usize, h: usize, moving: &[bool]) -> Option<[usize; 4]> {
    let (bw, bh) = (w / B, h / B);
    let dil = dilate(moving, w, h, 7);
    let mut weight = vec![0f32; bw * bh];
    let mut seen = vec![0u32; 1 << 15];
    for by in 0..bh {
        for bx in 0..bw {
            let stamp = (by * bw + bx + 1) as u32;
            let (colours, lo, hi) = block_colours(rgb, w, bx, by, &mut seen, stamp);
            let (mut raw, mut wide) = (0u32, 0u32);
            for y in by * B..(by + 1) * B {
                for i in y * w + bx * B..y * w + (bx + 1) * B {
                    raw += moving[i] as u32;
                    wide += dil[i] as u32;
                }
            }
            let n = (B * B) as f32;
            let text = colours <= 40 && hi - lo > 60;
            let busy = raw as f32 / n >= 0.9;
            let picture = (wide as f32 / n > 0.3 && !text) || busy;
            weight[by * bw + bx] = if picture { 1.0 } else { -1.0 } - if text && !busy { 1.0 } else { 0.0 };
        }
    }
    let (score, [x0, y0, x1, y1]) = max_rect(&weight, bw, bh)?;
    if score < MIN_BLOCKS {
        return None;
    }
    Some(snap([x0 * B, y0 * B, x1 * B, y1 * B], moving, w, h))
}

/// Square dilation by r pixels: two passes of "any set within r", via prefix counts.
fn dilate(m: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    fn pass(src: &[bool], n: usize, lines: usize, at: impl Fn(usize, usize) -> usize, r: usize) -> Vec<bool> {
        let mut out = vec![false; src.len()];
        let mut sum = vec![0u32; n + 1];
        for l in 0..lines {
            for i in 0..n {
                sum[i + 1] = sum[i] + src[at(l, i)] as u32;
            }
            for i in 0..n {
                out[at(l, i)] = sum[(i + r + 1).min(n)] > sum[i.saturating_sub(r)];
            }
        }
        out
    }
    let rows = pass(m, w, h, |y, x| y * w + x, r);
    pass(&rows, h, w, |x, y| y * w + x, r)
}

/// Maximum-sum sub-rectangle (Kadane over column sums): (sum, [x0, y0, x1, y1]) in blocks.
fn max_rect(wt: &[f32], bw: usize, bh: usize) -> Option<(f32, [usize; 4])> {
    let mut best: Option<(f32, [usize; 4])> = None;
    let mut col = vec![0f32; bw];
    for top in 0..bh {
        col.iter_mut().for_each(|c| *c = 0.0);
        for bot in top..bh {
            for (c, v) in col.iter_mut().zip(&wt[bot * bw..(bot + 1) * bw]) {
                *c += v;
            }
            let (mut cur, mut start) = (0f32, 0);
            for (j, &v) in col.iter().enumerate() {
                if cur <= 0.0 {
                    (cur, start) = (v, j);
                } else {
                    cur += v;
                }
                if best.is_none_or(|(b, _)| cur > b) {
                    best = Some((cur, [start, top, j + 1, bot + 1]));
                }
            }
        }
    }
    best
}

/// Move each edge within 32 px to where motion density changes most (inside high, outside
/// low); edges within 6 px of the display edge go to it.
fn snap(b: [usize; 4], m: &[bool], w: usize, h: usize) -> [usize; 4] {
    let [x0, y0, x1, y1] = b;
    let mut cols = vec![0f32; w];
    let mut rows = vec![0f32; h];
    for y in 0..h {
        for x in 0..w {
            if m[y * w + x] {
                if (y0..y1).contains(&y) {
                    cols[x] += 1.0;
                }
                if (x0..x1).contains(&x) {
                    rows[y] += 1.0;
                }
            }
        }
    }
    let mean = |p: &[f32]| if p.is_empty() { 0.0 } else { p.iter().sum::<f32>() / p.len() as f32 };
    let best = |p: &[f32], at: usize, inside_after: bool| {
        let (lo, hi) = (at.saturating_sub(2 * B).max(1), (at + 2 * B).min(p.len() - 1));
        let contrast = |k: usize| {
            let (before, after) = (mean(&p[k.saturating_sub(6)..k]), mean(&p[k..(k + 6).min(p.len())]));
            if inside_after { after - before } else { before - after }
        };
        // First maximum, like Python's max().
        (lo..hi).fold((lo, f32::MIN), |(bk, bc), k| { let c = contrast(k); if c > bc { (k, c) } else { (bk, bc) } }).0
    };
    let mut r = [best(&cols, x0, true), best(&rows, y0, true), best(&cols, x1, false), best(&rows, y1, false)];
    if r[0] <= 6 { r[0] = 0 }
    if r[1] <= 6 { r[1] = 0 }
    if w - r[2] <= 6 { r[2] = w }
    if h - r[3] <= 6 { r[3] = h }
    if r[2] <= r[0] || r[3] <= r[1] { b } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 640x360 screen: grey page, a chat column on the right that scrolls a line every
    /// fourth frame (a message every ~2 s), a noisy moving picture at x 64..448, y 48..264.
    /// Known limit: chat scrolling every frame for the whole window changes ~all pixels
    /// and is then taken for picture.
    fn scene(t: u32) -> (Vec<[u8; 3]>, usize, usize) {
        let (w, h) = (640, 360);
        let mut px = vec![[40u8, 40, 44]; w * h];
        let s = 14 * (t as usize / 4);
        for y in 0..h {
            for x in 480..w {
                if ((y + s) % 14) < 9 && (x * 7 + (y + s) * 3) % 11 < 3 {
                    px[y * w + x] = [230, 230, 230];
                }
            }
        }
        for y in 48..264 {
            for x in 64..448 {
                let v = ((x * 31 + y * 17 + t as usize * 97) % 251) as u8;
                px[y * w + x] = [v, v / 2 + 60, 255 - v];
            }
        }
        (px, w, h)
    }

    #[test]
    fn finds_the_moving_picture_not_the_chat() {
        let (a, w, h) = scene(0);
        let mut moving = vec![false; w * h];
        for t in 1..16 {
            let (b, _, _) = scene(t);
            for (m, (p, q)) in moving.iter_mut().zip(a.iter().zip(&b)) {
                *m |= luma_diff(*p, *q) > 10;
            }
        }
        let r = find_in(&a, w, h, &moving).expect("found");
        assert!(r[0].abs_diff(64) <= 4 && r[1].abs_diff(48) <= 4 && r[2].abs_diff(448) <= 4 && r[3].abs_diff(264) <= 4, "{r:?}");
    }

    /// Auto fed raw w x h frames.
    fn auto_from(frames: impl Iterator<Item = Vec<[u8; 3]>>, w: usize, h: usize) -> Auto {
        let mut a = Auto { w, h, changed: vec![0; w * h], diff: vec![false; w * h], ..Auto::default() };
        for f in frames {
            std::mem::swap(&mut a.prev, &mut a.cur);
            a.cur = f;
            a.compare();
        }
        a
    }

    /// A 640x360 video pane at 64..448 x 48..264 whose picture is still except a 128x96
    /// patch (a calm scene), with a cut every 8th frame; chat on the right as in `scene`.
    fn calm(t: u32) -> Vec<[u8; 3]> {
        let (mut px, w, _) = scene(t);
        let shot = (t / 8) as usize;
        for y in 48..264 {
            for x in 64..448 {
                let moving = (192..320).contains(&x) && (96..192).contains(&y);
                let k = if moving { t as usize * 97 } else { shot * 53 };
                let v = ((x / 8 * 31 + y / 8 * 17 + k) % 200) as u8;
                px[y * w + x] = [v, v / 2 + 60, 255 - v];
            }
        }
        px
    }

    #[test]
    fn a_calm_scene_still_finds_the_whole_pane() {
        let a = auto_from((0..40).map(calm), 640, 360);
        let r = a.find().expect("found");
        let want = Rect::new(64.0 / 640.0, 48.0 / 360.0, 448.0 / 640.0, 264.0 / 360.0);
        assert!(r.iou(want) >= 0.9, "{r:?}");
    }

    #[test]
    fn without_cuts_only_the_patch_moves() {
        let a = auto_from((0..7).map(calm), 640, 360);
        let r = a.find().expect("found");
        assert!(r.w() < 0.35, "no cut seen yet, so just the patch: {r:?}");
    }

    #[test]
    fn sticky_grows_fast_and_shrinks_slowly() {
        let (big, small) = (Rect::new(0.1, 0.1, 0.7, 0.7), Rect::new(0.3, 0.3, 0.5, 0.5));
        let (mut s, hold) = (Sticky::default(), 15);
        s.offer(Some(big), hold);
        assert_eq!(s.current(), None);
        s.offer(Some(big), hold);
        assert_eq!(s.current(), Some(big));
        for _ in 0..hold - 1 {
            s.offer(Some(small), hold);
        }
        assert_eq!(s.current(), Some(big), "calm scene: keep the pane");
        s.offer(Some(small), hold);
        assert_eq!(s.current(), Some(small));
        let moved = Rect::new(0.5, 0.5, 0.9, 0.9);
        s.offer(Some(moved), hold);
        s.offer(Some(moved), hold);
        assert_eq!(s.current(), Some(moved));
        for _ in 0..hold - 1 {
            s.offer(None, hold);
        }
        assert_eq!(s.current(), Some(moved), "paused: keep the box for a while");
        s.offer(Some(moved), hold);
        for _ in 0..hold - 1 {
            s.offer(None, hold);
        }
        assert_eq!(s.current(), Some(moved), "motion resets the count");
        s.offer(None, hold);
        assert_eq!(s.current(), None, "nothing moving: whole display");
    }

    #[test]
    fn nothing_moving_finds_nothing() {
        let (a, w, h) = scene(0);
        assert_eq!(find_in(&a, w, h, &vec![false; w * h]), None);
    }

    #[test]
    fn dilate_matches_brute_force() {
        let (w, h) = (23, 17);
        let m: Vec<bool> = (0..w * h).map(|i| (i * 37 + i / 7) % 19 == 0).collect();
        let d = dilate(&m, w, h, 3);
        for y in 0..h {
            for x in 0..w {
                let brute = (y.saturating_sub(3)..(y + 4).min(h)).any(|yy| (x.saturating_sub(3)..(x + 4).min(w)).any(|xx| m[yy * w + xx]));
                assert_eq!(d[y * w + x], brute, "({x},{y})");
            }
        }
    }

    #[test]
    fn max_rect_finds_the_positive_block() {
        let (bw, bh) = (6, 5);
        let mut wt = vec![-1f32; bw * bh];
        for y in 1..4 {
            for x in 2..5 {
                wt[y * bw + x] = 1.0;
            }
        }
        assert_eq!(max_rect(&wt, bw, bh), Some((9.0, [2, 1, 5, 4])));
    }
}
