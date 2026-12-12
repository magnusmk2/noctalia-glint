//! Letterbox and pillarbox detection from row and column luma profiles. Pure.
//!
//! Conservative by design: bars must be dark, paired (top with bottom, left with
//! right) and roughly symmetric, the picture must keep at least half of each axis,
//! and a new crop must be stable for `APPLY_MS` before it is used. A black frame
//! keeps the current crop; returning to the full picture needs `RELEASE_MS`.

use crate::color::Rect;

const DARK: f32 = 0.06; // sRGB luma
const MIN_BAR: f32 = 0.02; // ignore bars thinner than 2 %
const SYMMETRY: f32 = 0.03; // max |top - bottom| (fraction of the axis)
const MIN_CONTENT: f32 = 0.5;
const SNAP: f32 = 0.005; // candidates closer than this count as the same crop
pub const APPLY_MS: f32 = 1000.0;
pub const RELEASE_MS: f32 = 400.0;

/// Dark margins at each end of a profile, as fractions of its length. `None` if the
/// whole profile is dark (a black frame says nothing about bars).
fn margins(p: &[f32]) -> Option<(f32, f32)> {
    let n = p.len();
    let lead = p.iter().take_while(|v| **v < DARK).count();
    if lead == n {
        return None;
    }
    let tail = p.iter().rev().take_while(|v| **v < DARK).count();
    Some((lead as f32 / n as f32, tail as f32 / n as f32))
}

/// Paired, symmetric bars on one axis, or 0.
fn paired(m: (f32, f32)) -> f32 {
    let (a, b) = m;
    if a >= MIN_BAR && b >= MIN_BAR && (a - b).abs() <= SYMMETRY {
        let bar = a.min(b);
        if 1.0 - 2.0 * bar >= MIN_CONTENT {
            return bar;
        }
    }
    0.0
}

/// The content rectangle the profiles suggest, or `None` for a black frame.
pub fn measure(rows: &[f32], cols: &[f32]) -> Option<Rect> {
    let v = paired(margins(rows)?);
    let h = paired(margins(cols)?);
    Some(Rect::new(h, v, 1.0 - h, 1.0 - v))
}

fn close(a: Rect, b: Rect) -> bool {
    (a.x0 - b.x0).abs() < SNAP && (a.y0 - b.y0).abs() < SNAP && (a.x1 - b.x1).abs() < SNAP && (a.y1 - b.y1).abs() < SNAP
}

pub struct Detector {
    applied: Rect,
    candidate: Option<(Rect, f32)>,
}

impl Default for Detector {
    fn default() -> Self {
        Detector { applied: Rect::FULL, candidate: None }
    }
}

impl Detector {
    pub fn applied(&self) -> Rect {
        self.applied
    }

    /// Feed one measurement at time `now_ms`; returns the crop to use.
    pub fn update(&mut self, now_ms: f32, rows: &[f32], cols: &[f32]) -> Rect {
        let Some(seen) = measure(rows, cols) else {
            self.candidate = None;
            return self.applied;
        };
        if close(seen, self.applied) {
            self.candidate = None;
            return self.applied;
        }
        let since = match self.candidate {
            Some((c, t)) if close(c, seen) => t,
            _ => {
                self.candidate = Some((seen, now_ms));
                now_ms
            }
        };
        // Growing the picture (bars shrinking or gone) is safe sooner than cropping.
        let grows = seen.w() * seen.h() > self.applied.w() * self.applied.h();
        let wait = if grows { RELEASE_MS } else { APPLY_MS };
        if now_ms - since >= wait {
            self.applied = seen;
            self.candidate = None;
        }
        self.applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile of `n` samples with `a` dark at the start and `b` dark at the end.
    fn prof(n: usize, a: usize, b: usize, level: f32) -> Vec<f32> {
        (0..n).map(|i| if i < a || i >= n - b { 0.01 } else { level }).collect()
    }

    #[test]
    fn detects_letterbox_and_pillarbox() {
        let r = measure(&prof(100, 12, 12, 0.5), &prof(100, 0, 0, 0.5)).unwrap();
        assert_eq!((r.y0, r.y1, r.x0, r.x1), (0.12, 0.88, 0.0, 1.0));
        let r = measure(&prof(100, 0, 0, 0.5), &prof(100, 13, 12, 0.5)).unwrap();
        assert_eq!((r.x0, r.x1), (0.12, 0.88));
    }

    #[test]
    fn rejects_asymmetric_thin_and_huge_bars() {
        let full = prof(100, 0, 0, 0.5);
        assert_eq!(measure(&prof(100, 12, 2, 0.5), &full).unwrap(), Rect::FULL); // subtitles below one bar
        assert_eq!(measure(&prof(100, 1, 1, 0.5), &full).unwrap(), Rect::FULL);
        assert_eq!(measure(&prof(100, 30, 30, 0.5), &full).unwrap(), Rect::FULL);
        assert!(measure(&prof(100, 0, 0, 0.0), &full).is_none());
    }

    #[test]
    fn applies_after_stability_and_holds_through_black() {
        let mut d = Detector::default();
        let (lb, cols) = (prof(100, 12, 12, 0.5), prof(100, 0, 0, 0.5));
        assert_eq!(d.update(0.0, &lb, &cols), Rect::FULL);
        assert_eq!(d.update(900.0, &lb, &cols), Rect::FULL);
        let crop = d.update(1000.0, &lb, &cols);
        assert_eq!(crop.y0, 0.12);
        // Black frame: hold.
        let black = prof(100, 0, 0, 0.0);
        assert_eq!(d.update(1100.0, &black, &cols), crop);
        // Back to full picture after RELEASE_MS.
        let full = prof(100, 0, 0, 0.5);
        assert_eq!(d.update(1200.0, &full, &cols), crop);
        assert_eq!(d.update(1600.0, &full, &cols), Rect::FULL);
    }

    #[test]
    fn flicker_restarts_the_timer() {
        let mut d = Detector::default();
        let cols = prof(100, 0, 0, 0.5);
        d.update(0.0, &prof(100, 12, 12, 0.5), &cols);
        d.update(600.0, &prof(100, 20, 20, 0.5), &cols);
        assert_eq!(d.update(1200.0, &prof(100, 20, 20, 0.5), &cols), Rect::FULL);
        assert_eq!(d.update(1600.0, &prof(100, 20, 20, 0.5), &cols).y0, 0.2);
    }
}
