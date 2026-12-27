//! Mouse deltas on a window that leans away, made even in the window's own pixels.

use cgmath::InnerSpace;
use smithay::utils::{Logical, Point};
use spatil_world::even_motion::{even_delta, weight};

use crate::input::contact::{ContactKind, toward_eye};
use crate::input::raycast;
use crate::state::SpatilState;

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
