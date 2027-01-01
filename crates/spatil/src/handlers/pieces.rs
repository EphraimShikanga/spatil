//! Which pixels of a buffer a commit changed.

use smithay::utils::{Logical, Rectangle, Size, Transform};
use smithay::wayland::compositor::Damage;

/// `[x, y, w, h]` in the buffer's own pixels.
pub type Piece = [u32; 4];

/// More pieces than this are copied as the one rectangle round them.
const MOST_PIECES: usize = 16;

/// How a surface shows its buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub buffer: (u32, u32),
    pub scale: i32,
    pub transform: Transform,
    /// The viewport's part of the buffer, and its size on the surface.
    pub crop: Option<Rectangle<f64, Logical>>,
    pub size: Option<Size<i32, Logical>>,
}

impl Fit {
    /// The surface's own pixels to the buffer's: where the first one is, and how many make one.
    fn to_buffer(self) -> Option<[(f64, f64); 2]> {
        let scale = f64::from(self.scale);
        let (width, height) = (f64::from(self.buffer.0), f64::from(self.buffer.1));
        if self.scale < 1 || width % scale != 0.0 || height % scale != 0.0 {
            return None;
        }
        let crop = self.crop.unwrap_or_else(|| Rectangle::from_size((width / scale, height / scale).into()));
        let size = self.size.map_or(crop.size, |size| size.to_f64());
        let side = |from: f64, length: f64, on_surface: f64| (on_surface >= 1.0 && length > 0.0).then(|| (from * scale, length / on_surface * scale));
        Some([side(crop.loc.x, crop.size.w, size.w)?, side(crop.loc.y, crop.size.h, size.h)?])
    }
}

/// What has to be copied. None: all of it, because the app says so or what it says isn't clear.
pub fn changed(damage: &[Damage], fit: &Fit) -> Option<Vec<Piece>> {
    if damage.is_empty() || fit.transform != Transform::Normal {
        return None;
    }
    let to_buffer = fit.to_buffer()?;
    // A stretched picture mixes neighbours.
    let more = if fit.crop.is_some() || fit.size.is_some() { 1.0 } else { 0.0 };
    let side = |at: i32, length: i32, (from, per_pixel): (f64, f64), more: f64, whole: u32| {
        if length <= 0 {
            return None;
        }
        let (start, end) = (f64::from(at), f64::from(at) + f64::from(length));
        let whole = f64::from(whole);
        let start = ((from + start * per_pixel).floor() - more).clamp(0.0, whole);
        let end = ((from + end * per_pixel).ceil() + more).clamp(0.0, whole);
        (end > start).then_some((start as u32, (end - start) as u32))
    };
    let mut pieces = Vec::with_capacity(damage.len().min(MOST_PIECES));
    for one in damage {
        let (loc, size, [across, down], more) = match one {
            Damage::Surface(r) => ((r.loc.x, r.loc.y), (r.size.w, r.size.h), to_buffer, more),
            Damage::Buffer(r) => ((r.loc.x, r.loc.y), (r.size.w, r.size.h), [(0.0, 1.0); 2], 0.0),
        };
        let (x, w) = side(loc.0, size.0, across, more, fit.buffer.0)?;
        let (y, h) = side(loc.1, size.1, down, more, fit.buffer.1)?;
        let piece = [x, y, w, h];
        if !pieces.contains(&piece) {
            pieces.push(piece);
        }
    }
    if pieces.len() > MOST_PIECES {
        pieces = vec![round(&pieces)];
    }
    let pixels: u64 = pieces.iter().map(|[_, _, w, h]| u64::from(*w) * u64::from(*h)).sum();
    (pixels < u64::from(fit.buffer.0) * u64::from(fit.buffer.1)).then_some(pieces)
}

/// The smallest rectangle with all of `pieces` in it.
fn round(pieces: &[Piece]) -> Piece {
    let [left, top, right, bottom] = pieces.iter().fold([u32::MAX, u32::MAX, 0, 0], |[l, t, r, b], [x, y, w, h]| {
        [l.min(*x), t.min(*y), r.max(x + w), b.max(y + h)]
    });
    [left, top, right - left, bottom - top]
}

#[cfg(test)]
#[path = "../tests/handlers/pieces.rs"]
mod tests;
