//! Frame sampling and the colour pipeline. Pure: no I/O, unit-tested.
//!
//! Sampling works in linear light on a fixed grid per region, so the cost per channel
//! does not depend on the capture resolution.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// Little-endian 0xXXRRGGBB: bytes B, G, R, X (also ARGB8888).
    Xrgb8888,
    /// Little-endian 0xXXBBGGRR: bytes R, G, B, X (also ABGR8888).
    Xbgr8888,
    /// 2:10:10:10 with red in the high bits (also ARGB2101010).
    Xrgb2101010,
    /// 2:10:10:10 with blue in the high bits (also ABGR2101010).
    Xbgr2101010,
}

/// A borrowed, packed 32-bit-per-pixel frame.
pub struct FrameView<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: PixelFormat,
    pub y_invert: bool,
    /// Output transform (wl_output values). The compositor hands over pixels in the
    /// output's native orientation; sampling coordinates are logical (as displayed).
    pub transform: u32,
}

/// Normalised rectangle, 0..1 in both axes, x0 < x1 and y0 < y1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub const FULL: Rect = Rect { x0: 0.0, y0: 0.0, x1: 1.0, y1: 1.0 };
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        let c = |v: f32| v.clamp(0.0, 1.0);
        let (x0, x1) = (c(x0.min(x1)), c(x0.max(x1)));
        let (y0, y1) = (c(y0.min(y1)), c(y0.max(y1)));
        Rect { x0, y0, x1, y1 }
    }
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
    /// Map a rect expressed relative to `self` into `self`'s parent space.
    pub fn place(&self, inner: Rect) -> Rect {
        Rect::new(
            self.x0 + inner.x0 * self.w(),
            self.y0 + inner.y0 * self.h(),
            self.x0 + inner.x1 * self.w(),
            self.y0 + inner.y1 * self.h(),
        )
    }
    /// Express `outer` (in parent space) relative to `self`. Inverse of `place`.
    pub fn relative(&self, outer: Rect) -> Rect {
        let (w, h) = (self.w().max(1e-6), self.h().max(1e-6));
        Rect::new((outer.x0 - self.x0) / w, (outer.y0 - self.y0) / h, (outer.x1 - self.x0) / w, (outer.y1 - self.y0) / h)
    }
    pub fn iou(&self, o: Rect) -> f32 {
        let iw = (self.x1.min(o.x1) - self.x0.max(o.x0)).max(0.0);
        let ih = (self.y1.min(o.y1) - self.y0.max(o.y0)).max(0.0);
        let i = iw * ih;
        i / (self.w() * self.h() + o.w() * o.h() - i).max(1e-9)
    }
    /// The overlap, or None when they do not overlap.
    pub fn intersect(&self, o: Rect) -> Option<Rect> {
        let r = Rect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1));
        (self.x0.max(o.x0) < self.x1.min(o.x1) && self.y0.max(o.y0) < self.y1.min(o.y1)).then_some(r)
    }
    /// Share of `self`'s area that lies inside `o`.
    pub fn inside(&self, o: Rect) -> f32 {
        self.intersect(o).map_or(0.0, |i| i.w() * i.h() / (self.w() * self.h()).max(1e-9))
    }
    pub fn union(a: Rect, b: Rect) -> Rect {
        Rect::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1))
    }
}

/// Linear-light RGB, components nominally 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb { r: 0.0, g: 0.0, b: 0.0 };
    pub fn max(&self) -> f32 {
        self.r.max(self.g).max(self.b)
    }
    pub fn luma(&self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
    fn map(self, f: impl Fn(f32) -> f32) -> Rgb {
        Rgb { r: f(self.r), g: f(self.g), b: f(self.b) }
    }
    /// sRGB-encoded 8-bit hex, for status output.
    pub fn srgb8(&self) -> [u8; 3] {
        let e = |v: f32| (encode_srgb(v) * 255.0).round() as u8;
        [e(self.r), e(self.g), e(self.b)]
    }
    pub fn hex(&self) -> String {
        let [r, g, b] = self.srgb8();
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

fn lut8() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| decode_srgb(i as f32 / 255.0)))
}

pub fn decode_srgb(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

pub fn encode_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

impl FrameView<'_> {
    /// sRGB-encoded 8-bit components of pixel (x, y), top-left origin.
    #[inline]
    pub fn rgb8(&self, x: u32, y: u32) -> [u8; 3] {
        let row = if self.y_invert { self.height - 1 - y } else { y };
        let i = (row * self.stride + x * 4) as usize;
        let p = &self.data[i..i + 4];
        match self.format {
            PixelFormat::Xrgb8888 => [p[2], p[1], p[0]],
            PixelFormat::Xbgr8888 => [p[0], p[1], p[2]],
            PixelFormat::Xrgb2101010 | PixelFormat::Xbgr2101010 => {
                let w = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                let (hi, mid, lo) = (((w >> 22) & 0xff) as u8, ((w >> 12) & 0xff) as u8, ((w >> 2) & 0xff) as u8);
                if self.format == PixelFormat::Xrgb2101010 { [hi, mid, lo] } else { [lo, mid, hi] }
            }
        }
    }

    /// Width and height as displayed: swapped for 90/270-degree transforms.
    pub fn logical_size(&self) -> (u32, u32) {
        if self.transform % 2 == 1 { (self.height, self.width) } else { (self.width, self.height) }
    }

    /// Buffer pixel holding logical (displayed) pixel (x, y).
    #[inline]
    pub fn to_buffer(&self, x: u32, y: u32) -> (u32, u32) {
        let (w, h) = (self.width - 1, self.height - 1);
        match self.transform {
            1 => (y, h - x),
            2 => (w - x, h - y),
            3 => (w - y, x),
            4 => (w - x, y),
            5 => (y, x),
            6 => (x, h - y),
            7 => (w - y, h - x),
            _ => (x, y),
        }
    }

    /// Visit up to `nx` by `ny` evenly spaced pixel centres inside `rect` (logical).
    fn grid(&self, rect: Rect, nx: u32, ny: u32, mut f: impl FnMut([u8; 3])) {
        let (lw, lh) = self.logical_size();
        if lw == 0 || lh == 0 {
            return;
        }
        let px0 = rect.x0 * lw as f32;
        let py0 = rect.y0 * lh as f32;
        let pw = (rect.w() * lw as f32).max(1.0);
        let ph = (rect.h() * lh as f32).max(1.0);
        let nx = nx.clamp(1, (pw as u32).max(1));
        let ny = ny.clamp(1, (ph as u32).max(1));
        for j in 0..ny {
            let y = ((py0 + (j as f32 + 0.5) * ph / ny as f32) as u32).min(lh - 1);
            for i in 0..nx {
                let x = ((px0 + (i as f32 + 0.5) * pw / nx as f32) as u32).min(lw - 1);
                let (bx, by) = self.to_buffer(x, y);
                f(self.rgb8(bx, by));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleMode {
    /// Plain mean in linear light.
    Natural,
    /// Hue weighted toward saturated pixels; brightness from the plain mean.
    Vivid,
}

/// Grid size per region. 48x16 = 768 samples: enough to be stable, cheap at any resolution.
pub const GRID_X: u32 = 48;
pub const GRID_Y: u32 = 16;

pub fn sample(frame: &FrameView, rect: Rect, mode: SampleMode) -> Rgb {
    let lut = lut8();
    let (mut sum, mut wsum) = (Rgb::BLACK, Rgb::BLACK);
    let (mut n, mut wn) = (0f32, 0f32);
    frame.grid(rect, GRID_X, GRID_Y, |[r, g, b]| {
        let c = Rgb { r: lut[r as usize], g: lut[g as usize], b: lut[b as usize] };
        sum.r += c.r;
        sum.g += c.g;
        sum.b += c.b;
        n += 1.0;
        if mode == SampleMode::Vivid {
            let (mx, mn) = (r.max(g).max(b) as f32, r.min(g).min(b) as f32);
            let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
            // Colourful, reasonably bright pixels dominate; greys still count a little.
            let w = 0.02 + sat * sat * (mx / 255.0);
            wsum.r += c.r * w;
            wsum.g += c.g * w;
            wsum.b += c.b * w;
            wn += w;
        }
    });
    if n == 0.0 {
        return Rgb::BLACK;
    }
    let mean = sum.map(|v| v / n);
    if mode == SampleMode::Natural || wn == 0.0 {
        return mean;
    }
    let vivid = wsum.map(|v| v / wn);
    let (vm, mm) = (vivid.max(), mean.max());
    if vm <= 1e-6 { mean } else { vivid.map(|v| v * mm / vm) }
}

/// Mean sRGB-encoded luma (0..1) of each row and each column of `rect`, sampled on
/// a coarse grid. Used by the black-bar detector.
pub fn profiles(frame: &FrameView, rect: Rect, rows: u32, cols: u32) -> (Vec<f32>, Vec<f32>) {
    let luma = |[r, g, b]: [u8; 3]| (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0;
    let mut row = vec![0f32; rows as usize];
    let mut col = vec![0f32; cols as usize];
    for (j, out) in row.iter_mut().enumerate() {
        let y0 = rect.y0 + rect.h() * j as f32 / rows as f32;
        let r = Rect::new(rect.x0, y0, rect.x1, y0 + rect.h() / rows as f32);
        let (mut s, mut n) = (0f32, 0f32);
        frame.grid(r, 24, 1, |p| {
            s += luma(p);
            n += 1.0;
        });
        *out = if n > 0.0 { s / n } else { 0.0 };
    }
    for (i, out) in col.iter_mut().enumerate() {
        let x0 = rect.x0 + rect.w() * i as f32 / cols as f32;
        let r = Rect::new(x0, rect.y0, x0 + rect.w() / cols as f32, rect.y1);
        let (mut s, mut n) = (0f32, 0f32);
        frame.grid(r, 1, 24, |p| {
            s += luma(p);
            n += 1.0;
        });
        *out = if n > 0.0 { s / n } else { 0.0 };
    }
    (row, col)
}

/// User-facing colour settings, already validated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Output scale, 0..1.
    pub brightness: f32,
    /// 1 = unchanged, 0 = grey, >1 = more saturated.
    pub saturation: f32,
    /// Applied to the encoded output: >1 deepens mid-tones.
    pub gamma: f32,
    /// Smoothing time constant in ms; 0 disables smoothing.
    pub response_ms: f32,
    /// How strongly a large change shortens the time constant (scene cuts).
    pub cut_boost: f32,
}

pub fn adjust(c: Rgb, look: &Look) -> Rgb {
    let l = c.luma();
    let s = look.saturation;
    let c = c.map(|v| (l + (v - l) * s).max(0.0));
    // Saturation can push one channel above 1; scale back rather than clip the hue.
    let m = c.max();
    let c = if m > 1.0 { c.map(|v| v / m) } else { c };
    c.map(|v| v * look.brightness)
}

/// Exponential smoothing on elapsed time, so the feel is the same at any FPS.
#[derive(Default)]
pub struct Smoother {
    state: Vec<Rgb>,
}

impl Smoother {
    pub fn step(&mut self, target: &[Rgb], dt_ms: f32, look: &Look) -> &[Rgb] {
        if self.state.len() != target.len() || look.response_ms <= 0.0 {
            self.state.clear();
            self.state.extend_from_slice(target);
            return &self.state;
        }
        for (s, t) in self.state.iter_mut().zip(target) {
            let delta = (s.r - t.r).abs().max((s.g - t.g).abs()).max((s.b - t.b).abs());
            let tau = look.response_ms / (1.0 + look.cut_boost * delta);
            let a = 1.0 - (-dt_ms.max(0.0) / tau).exp();
            s.r += (t.r - s.r) * a;
            s.g += (t.g - s.g) * a;
            s.b += (t.b - s.b) * a;
        }
        &self.state
    }
}

/// Encode a linear colour for HueStream: sRGB transfer, then the user gamma, 16-bit.
pub fn to_wire(c: Rgb, gamma: f32) -> [u16; 3] {
    let e = |v: f32| (encode_srgb(v).powf(gamma) * 65535.0).round() as u16;
    [e(c.r), e(c.g), e(c.b)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        px.iter().copied().cycle().take((w * h * 4) as usize).collect()
    }

    const LOOK: Look = Look { brightness: 1.0, saturation: 1.0, gamma: 1.0, response_ms: 100.0, cut_boost: 0.0 };

    #[test]
    fn formats_decode_red() {
        let cases = [
            (PixelFormat::Xrgb8888, [0u8, 0, 255, 0]),
            (PixelFormat::Xbgr8888, [255, 0, 0, 0]),
            (PixelFormat::Xrgb2101010, (0x3ffu32 << 20).to_le_bytes()),
            (PixelFormat::Xbgr2101010, 0x3ffu32.to_le_bytes()),
        ];
        for (format, px) in cases {
            let data = solid(4, 4, px);
            let f = FrameView { data: &data, width: 4, height: 4, stride: 16, format, y_invert: false, transform: 0 };
            assert_eq!(f.rgb8(1, 2), [255, 0, 0], "{format:?}");
        }
    }

    #[test]
    fn samples_halves_and_y_invert() {
        // Top half red, bottom half blue (Xbgr8888: R,G,B,X).
        let (w, h) = (8u32, 8u32);
        let mut data = Vec::new();
        for y in 0..h {
            for _ in 0..w {
                data.extend_from_slice(if y < 4 { &[255, 0, 0, 0] } else { &[0, 0, 255, 0] });
            }
        }
        let mut f = FrameView { data: &data, width: w, height: h, stride: w * 4, format: PixelFormat::Xbgr8888, y_invert: false, transform: 0 };
        let top = sample(&f, Rect::new(0.0, 0.0, 1.0, 0.5), SampleMode::Natural);
        assert!(top.r > 0.99 && top.b < 0.01);
        f.y_invert = true;
        let top = sample(&f, Rect::new(0.0, 0.0, 1.0, 0.5), SampleMode::Natural);
        assert!(top.b > 0.99 && top.r < 0.01);
        let all = sample(&f, Rect::FULL, SampleMode::Natural);
        assert!((all.r - 0.5).abs() < 0.01 && (all.b - 0.5).abs() < 0.01);
    }

    #[test]
    fn vivid_favours_colour_but_keeps_brightness() {
        // Mostly grey with a quarter of saturated green.
        let (w, h) = (8u32, 8u32);
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(if x < 2 && y < 8 { &[0, 200, 0, 0] } else { &[120, 120, 120, 0] });
            }
        }
        let f = FrameView { data: &data, width: w, height: h, stride: w * 4, format: PixelFormat::Xbgr8888, y_invert: false, transform: 0 };
        let nat = sample(&f, Rect::FULL, SampleMode::Natural);
        let viv = sample(&f, Rect::FULL, SampleMode::Vivid);
        assert!(viv.g / (viv.r + 1e-6) > 3.0 * nat.g / nat.r);
        assert!((viv.max() - nat.max()).abs() < 1e-4);
    }

    #[test]
    fn smoothing_is_fps_invariant() {
        let target = [Rgb { r: 1.0, g: 0.0, b: 0.0 }];
        let run = |fps: f32| {
            let mut s = Smoother::default();
            s.step(&[Rgb::BLACK], 0.0, &LOOK);
            let steps = (fps * 0.2) as usize; // 200 ms
            let mut out = Rgb::BLACK;
            for _ in 0..steps {
                out = s.step(&target, 1000.0 / fps, &LOOK)[0];
            }
            out.r
        };
        let (a, b) = (run(30.0), run(120.0));
        assert!((a - b).abs() < 1e-3, "{a} vs {b}");
        assert!((a - (1.0 - (-2.0f32).exp())).abs() < 1e-3);
    }

    #[test]
    fn zero_response_bypasses_and_cuts_are_faster() {
        let mut look = LOOK;
        look.response_ms = 0.0;
        let mut s = Smoother::default();
        s.step(&[Rgb::BLACK], 0.0, &look);
        let t = [Rgb { r: 0.3, g: 0.2, b: 0.1 }];
        assert_eq!(s.step(&t, 33.0, &look)[0], t[0]);

        let slow = { let mut s = Smoother::default(); s.step(&[Rgb::BLACK], 0.0, &LOOK); s.step(&[Rgb { r: 1.0, ..Rgb::BLACK }], 33.0, &LOOK)[0].r };
        look = LOOK;
        look.cut_boost = 6.0;
        let fast = { let mut s = Smoother::default(); s.step(&[Rgb::BLACK], 0.0, &look); s.step(&[Rgb { r: 1.0, ..Rgb::BLACK }], 33.0, &look)[0].r };
        assert!(fast > slow * 2.0);
    }

    #[test]
    fn adjust_and_wire() {
        let grey = Rgb { r: 0.5, g: 0.5, b: 0.5 };
        assert_eq!(adjust(grey, &Look { saturation: 2.0, ..LOOK }), grey);
        let c = adjust(Rgb { r: 0.9, g: 0.5, b: 0.1 }, &Look { saturation: 3.0, ..LOOK });
        assert!(c.max() <= 1.0 + 1e-6 && c.b == 0.0);
        let half = adjust(Rgb { r: 1.0, g: 1.0, b: 1.0 }, &Look { brightness: 0.5, ..LOOK });
        assert_eq!(half.r, 0.5);
        assert_eq!(to_wire(Rgb { r: 1.0, g: 0.0, b: 0.0 }, 1.0), [65535, 0, 0]);
        assert_eq!(Rgb { r: 1.0, g: decode_srgb(128.0 / 255.0), b: 0.0 }.hex(), "#ff8000");
    }

    #[test]
    fn rect_place_relative_roundtrip() {
        let outer = Rect::new(0.0, 0.8, 1.0, 1.0);
        let inner = Rect::new(0.25, 0.9, 0.5, 1.0);
        let rel = outer.relative(inner);
        let back = outer.place(rel);
        for (a, b) in [(back.x0, inner.x0), (back.y0, inner.y0), (back.x1, inner.x1), (back.y1, inner.y1)] {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn every_transform_maps_each_logical_pixel_to_one_buffer_pixel() {
        let data = vec![0u8; 5 * 3 * 4];
        for t in 0..8 {
            let f = FrameView { data: &data, width: 5, height: 3, stride: 20, format: PixelFormat::Xbgr8888, y_invert: false, transform: t };
            let (lw, lh) = f.logical_size();
            assert_eq!((lw, lh), if t % 2 == 1 { (3, 5) } else { (5, 3) });
            let mut seen = std::collections::HashSet::new();
            for y in 0..lh {
                for x in 0..lw {
                    let (bx, by) = f.to_buffer(x, y);
                    assert!(bx < 5 && by < 3, "transform {t}: ({x},{y}) -> ({bx},{by})");
                    assert!(seen.insert((bx, by)), "transform {t} maps two pixels to ({bx},{by})");
                }
            }
        }
    }
}
