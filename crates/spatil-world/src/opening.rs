//! Where a new window opens: beside the window you're at, or in front of you.

use cgmath::{InnerSpace, Quaternion, Vector3};

use crate::body::{FLOOR_GAP, Family, Pose};
use crate::landing::{Screen, Window, landing_distance};

/// Between two windows side by side.
pub const GAP: f32 = 0.08;
/// A window this far behind the line still counts as in it.
const LINE_DEPTH: f32 = 0.2;
/// How much of the way back to where you'd stand must be clear of other windows.
const CLEAR_VIEW: f32 = 0.9;

/// Its size in world units, and what one of its pixels covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    pub size: [f32; 2],
    pub pixel: f32,
}

impl Opening {
    fn at(&self, centre: Vector3<f32>, rotation: Quaternion<f32>) -> Window {
        Window { centre, rotation, size: self.size, pixel: self.pixel }
    }

    /// Right of `at` and in line with it, past any of `others` already there.
    pub fn beside(&self, at: &Window, others: &[Window], screen: &Screen, family: Family) -> Window {
        let rotation = upright(at.rotation, family);
        let row = self.at(self.stand(at.centre, family), rotation);
        let edge = reach_along(at, row.right());
        let first = self.at(row.centre + row.right() * (edge + GAP + self.size[0] / 2.0), rotation);
        self.past(first, others, screen)
    }

    /// In front of someone standing at `pose`, on `screen`, or right of whatever is there.
    pub fn in_front(&self, pose: &Pose, others: &[Window], screen: &Screen, family: Family) -> Window {
        let pose = match family {
            Family::Ground { .. } => Pose { pitch: 0.0, ..*pose },
            Family::Open => *pose,
        };
        let distance = landing_distance(&self.at(pose.position, pose.rotation()), screen);
        let centre = pose.position + pose.through(screen.centre) * distance;
        self.past(self.at(self.stand(centre, family), pose.rotation()), others, screen)
    }

    /// On the floor, where there is one.
    fn stand(&self, centre: Vector3<f32>, family: Family) -> Vector3<f32> {
        match family {
            Family::Ground { floor, .. } => Vector3::new(centre.x, floor + FLOOR_GAP + self.size[1] / 2.0, centre.z),
            Family::Open => centre,
        }
    }

    /// The first spot from `first` to the right with no window in it, or between it and you.
    fn past(&self, first: Window, others: &[Window], screen: &Screen) -> Window {
        let (right, up, out) = (first.right(), first.up(), first.normal());
        let view = landing_distance(&first, screen) * CLEAR_VIEW;
        let mut spot = first;
        // Each step leaves at least one window behind for good.
        for _ in 0..others.len() {
            let edge = others
                .iter()
                .filter_map(|other| {
                    let to = other.centre - spot.centre;
                    let (x, y, z) = (to.dot(right), to.dot(up), to.dot(out));
                    let (w, h, d) = (reach_along(other, right), reach_along(other, up), reach_along(other, out));
                    let beside = x.abs() + 1e-4 >= w + self.size[0] / 2.0 + GAP;
                    let above = y.abs() >= h + self.size[1] / 2.0;
                    let away = z + d <= -LINE_DEPTH || z - d >= view;
                    (!beside && !above && !away).then_some(x + w)
                })
                .reduce(f32::max);
            let Some(edge) = edge else { break };
            spot.centre += right * (edge + GAP + self.size[0] / 2.0);
        }
        spot
    }
}

/// Half of what `window` covers along `axis`.
fn reach_along(window: &Window, axis: Vector3<f32>) -> f32 {
    (window.right().dot(axis).abs() * window.size[0] + window.up().dot(axis).abs() * window.size[1]) / 2.0
}

/// Windows on the ground stand straight, whatever they stand beside.
fn upright(rotation: Quaternion<f32>, family: Family) -> Quaternion<f32> {
    let Family::Ground { .. } = family else {
        return rotation;
    };
    let facing = Pose::facing(-(rotation * Vector3::unit_z()), rotation * Vector3::unit_y());
    Pose { pitch: 0.0, ..facing }.rotation()
}

#[cfg(test)]
#[path = "tests/opening.rs"]
mod tests;
