//! Mouse deltas on a window that leans away, made even in the window's own pixels.

use cgmath::InnerSpace;
use smithay::utils::{Logical, Point};

use crate::input::contact::{ContactKind, toward_eye};
use crate::input::raycast;
use crate::state::SpatilState;

/// Leans up to this get the whole correction; it is gone by `FADE_TO_DEG`.
pub const FADE_FROM_DEG: f64 = 60.0;
pub const FADE_TO_DEG: f64 = 75.0;
/// Surface pixels from a window's edge over which the correction fades out.
pub const EDGE_PX: f64 = 16.0;

/// Surface pixels per screen pixel: `[surface axis][screen axis]`.
pub type Jacobian = [[f64; 2]; 2];

/// The screen delta that moves the surface by `s·R·delta`, for `J = R·P` and `s = √|det J|`:
/// that is `s·P⁻¹·delta`, so neither `R` nor `J⁻¹` is needed. `None` for a degenerate `J`.
pub fn even_delta(j: Jacobian, delta: [f64; 2]) -> Option<[f64; 2]> {
    let a = j[0][0] * j[0][0] + j[1][0] * j[1][0];
    let b = j[0][0] * j[0][1] + j[1][0] * j[1][1];
    let d = j[0][1] * j[0][1] + j[1][1] * j[1][1];
    let det = a * d - b * b;
    if !det.is_finite() || det <= 1e-12 {
        return None;
    }
    // P = √(JᵀJ) in closed form for 2×2: (A + √det·I) / √(tr A + 2√det), and det P = √det A.
    let root = det.sqrt();
    let t = (a + d + 2.0 * root).sqrt();
    let (p00, p01, p11) = ((a + root) / t, b / t, (d + root) / t);
    // s·P⁻¹ = adj(P) · s / det P, with s = √det P.
    let k = 1.0 / root.sqrt();
    Some([k * (p11 * delta[0] - p01 * delta[1]), k * (p00 * delta[1] - p01 * delta[0])])
}

/// How much of the correction applies: all of it on a window that faces you, none edge-on or
/// at the window's very edge, so leaving a window is seamless.
pub fn weight(lean_deg: f64, edge_px: f64) -> f64 {
    let smooth = |x: f64| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    (1.0 - smooth((lean_deg - FADE_FROM_DEG) / (FADE_TO_DEG - FADE_FROM_DEG))) * smooth(edge_px / EDGE_PX)
}

impl SpatilState {
    /// `delta` (screen pixels, as libinput gave it) made even on the window under the pointer.
    pub fn even_pointer_delta(&self, delta: Point<f64, Logical>) -> Point<f64, Logical> {
        if self.drag.is_some() || self.navigate.is_some() {
            return delta;
        }
        let Some(contact) = self.pointer_contact() else { return delta };
        let (ContactKind::Surface(entity), Some(local)) = (contact.kind, contact.local) else { return delta };
        let Some(size) = raycast::entity_size(self, entity) else { return delta };
        let lean = toward_eye(contact.normal, &contact.ray).angle(-contact.ray.direction).0.to_degrees() as f64;
        let edge = local.x.min(local.y).min(size.0 as f64 - local.x).min(size.1 as f64 - local.y);
        let w = weight(lean, edge);
        if w <= 0.0 {
            return delta;
        }
        let at = self.pointer_location;
        let local_at = |dx: f64, dy: f64| raycast::surface_point(self, entity, at + Point::from((dx, dy)));
        let (Some(l), Some(r), Some(u), Some(d)) = (local_at(-1.0, 0.0), local_at(1.0, 0.0), local_at(0.0, -1.0), local_at(0.0, 1.0))
        else {
            return delta;
        };
        let j = [[(r.x - l.x) / 2.0, (d.x - u.x) / 2.0], [(r.y - l.y) / 2.0, (d.y - u.y) / 2.0]];
        let Some(even) = even_delta(j, [delta.x, delta.y]) else { return delta };
        Point::from((delta.x + w * (even[0] - delta.x), delta.y + w * (even[1] - delta.y)))
    }
}

#[cfg(test)]
#[path = "../tests/input/even_motion.rs"]
mod tests;
