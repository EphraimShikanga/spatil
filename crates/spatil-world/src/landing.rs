//! Where you end up in front of a window, on the screen it should land on.

use cgmath::{InnerSpace, Matrix3, Matrix4, Quaternion, Rotation, Vector3};

use crate::body::{FLOOR_GAP, Family, Pose};

/// How close to the floor the eye may land.
const EYE_CLEARANCE: f32 = 0.05;
/// Drawn smaller than this fraction of its real size, a window is too far to read.
pub const READABLE_SCALE: f32 = 0.6;
/// Nearer than these fractions of the distance you read it from, a window starts to turn
/// see-through, and is gone.
const SOLID_FROM: f32 = 0.5;
const GONE_AT: f32 = 0.2;

/// A screen as the body sees through it, on the plane one unit ahead (x right, y up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub centre: [f32; 2],
    pub half: [f32; 2],
    /// What one logical pixel covers on that plane.
    pub pixel: f32,
}

impl Screen {
    /// `lens` is left, right, bottom, top, as in `Camera::lens`.
    pub fn new(lens: [f32; 4], height_px: f32) -> Self {
        let [l, r, b, t] = lens;
        Self {
            centre: [(l + r) / 2.0, (b + t) / 2.0],
            half: [(r - l) / 2.0, (t - b) / 2.0],
            pixel: (t - b) / height_px.max(1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub centre: Vector3<f32>,
    pub rotation: Quaternion<f32>,
    /// World units.
    pub size: [f32; 2],
    /// World units one of its pixels covers.
    pub pixel: f32,
}

impl Window {
    /// From where a unit quad `width_px` pixels wide is drawn.
    pub fn drawn(model: &Matrix4<f32>, width_px: u32) -> Self {
        let (x, y) = (model.x.truncate(), model.y.truncate());
        let (w, h) = (x.magnitude().max(1e-6), y.magnitude().max(1e-6));
        let (right, up) = (x / w, y / h);
        Self {
            centre: model.w.truncate(),
            rotation: Matrix3::from_cols(right, up, right.cross(up)).into(),
            size: [w, h],
            pixel: w / width_px.max(1) as f32,
        }
    }

    pub fn normal(&self) -> Vector3<f32> {
        self.rotation.rotate_vector(Vector3::unit_z())
    }

    pub fn right(&self) -> Vector3<f32> {
        self.rotation.rotate_vector(Vector3::unit_x())
    }

    pub fn up(&self) -> Vector3<f32> {
        self.rotation.rotate_vector(Vector3::unit_y())
    }

    pub fn seen_from_behind(&self, eye: Vector3<f32>) -> bool {
        (eye - self.centre).dot(self.normal()) < 0.0
    }

    /// How solid it is for an eye at `eye`: 1, down to 0 as you walk through it.
    pub fn solidity(&self, eye: Vector3<f32>, screen: &Screen) -> f32 {
        let to = eye - self.centre;
        let aside = (to.dot(self.right()).abs() - self.size[0] / 2.0).max(0.0);
        let above = (to.dot(self.up()).abs() - self.size[1] / 2.0).max(0.0);
        let distance = Vector3::new(aside, above, to.dot(self.normal())).magnitude();
        let near = distance * screen.pixel / self.pixel;
        ((near - GONE_AT) / (SOLID_FROM - GONE_AT)).clamp(0.0, 1.0)
    }

    /// Its drawn size over its real size, for someone standing at `pose`.
    pub fn drawn_scale(&self, pose: &Pose, screen: &Screen) -> f32 {
        let depth = (self.centre - pose.position).dot(pose.forward());
        if depth <= 0.0 { 0.0 } else { self.pixel / (depth * screen.pixel) }
    }

    /// Whether all of it is on `screen` at its real size, flat on the glass.
    pub fn fills_its_part(&self, pose: &Pose, screen: &Screen) -> bool {
        const NEAR: f32 = 0.01;
        let axes = pose.axes();
        let to = self.centre - pose.position;
        let depth = to.dot(pose.forward());
        let whole = |axis: Vector3<f32>, i: usize| {
            (to.dot(axis) / depth - screen.centre[i]).abs() + self.size[i] / 2.0 / depth <= screen.half[i] + NEAR
        };
        (self.drawn_scale(pose, screen) - 1.0).abs() < NEAR
            && self.normal().dot(-pose.forward()) > 1.0 - 1e-4
            && whole(axes.x, 0)
            && whole(axes.y, 1)
    }

    pub fn readable(&self, pose: &Pose, screen: &Screen) -> bool {
        !self.seen_from_behind(pose.position) && self.drawn_scale(pose, screen) >= READABLE_SCALE
    }
}

/// A window of this size in front of someone at `pose`, on `screen`; on its feet where there is a
/// floor.
pub fn ahead_of(pose: &Pose, size: [f32; 2], pixel: f32, screen: &Screen, family: Family) -> Window {
    let pose = match family {
        Family::Ground { .. } => Pose { pitch: 0.0, ..*pose },
        Family::Open => *pose,
    };
    let mut window = Window { centre: pose.position, rotation: pose.rotation(), size, pixel };
    window.centre += pose.through(screen.centre) * landing_distance(&window, screen);
    if let Family::Ground { floor, .. } = family {
        window.centre.y = floor + FLOOR_GAP + size[1] / 2.0;
    }
    window
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub pose: Pose,
    /// The screen the window ends up on, which isn't always the one asked for.
    pub screen: usize,
}

/// The end pose in front of `window` on `screens[on]`.
pub fn land(window: &Window, screens: &[Screen], on: usize, family: Family) -> Landing {
    let pose = in_front_of(window, &screens[on]);
    let Family::Ground { floor, .. } = family else {
        return Landing { pose, screen: on };
    };
    let lowest_eye = floor + EYE_CLEARANCE;
    if pose.position.y >= lowest_eye {
        return Landing { pose, screen: on };
    }
    let screen = lowest(screens, on);
    let mut pose = in_front_of(window, &screens[screen]);
    pose.position.y = pose.position.y.max(lowest_eye);
    Landing { pose, screen }
}

/// The distance at which one window pixel is one screen pixel, or further if it won't fit.
pub fn landing_distance(window: &Window, screen: &Screen) -> f32 {
    (window.pixel / screen.pixel)
        .max(window.size[0] / (2.0 * screen.half[0]))
        .max(window.size[1] / (2.0 * screen.half[1]))
}

fn in_front_of(window: &Window, screen: &Screen) -> Pose {
    let mut pose = Pose::facing(-window.normal(), window.up());
    pose.position = window.centre - pose.through(screen.centre) * landing_distance(window, screen);
    pose
}

fn lowest(screens: &[Screen], on: usize) -> usize {
    let aside = |i: usize| (screens[i].centre[0] - screens[on].centre[0]).abs();
    (0..screens.len())
        .min_by(|&a, &b| {
            let (ya, yb) = (screens[a].centre[1], screens[b].centre[1]);
            if (ya - yb).abs() > 1e-3 { ya.total_cmp(&yb) } else { aside(a).total_cmp(&aside(b)) }
        })
        .unwrap_or(on)
}

#[cfg(test)]
#[path = "tests/landing.rs"]
mod tests;
