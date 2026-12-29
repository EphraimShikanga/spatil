//! Where you end up in front of a window, on the screen it should land on.

use cgmath::{InnerSpace, Matrix, Matrix3, Matrix4, Quaternion, Rotation, Vector3};

use crate::body::{FLOOR_GAP, Family, Pose};

/// How close to the floor the eye may land.
const EYE_CLEARANCE: f32 = 0.05;
/// Drawn smaller than this fraction of its real size, a window is too far to read.
pub const READABLE_SCALE: f32 = 0.6;
/// Nearer than these fractions of the distance you read it from, a window starts to turn
/// see-through, and is gone.
const SOLID_FROM: f32 = 0.5;
const GONE_AT: f32 = 0.2;

/// From a step back, no window is drawn larger than this share of its real size, nor takes more
/// than this share of the view's height.
const STOOD_BACK: f32 = 0.5;
/// The shares of the view a step back leaves free at each side, and above and below, where a
/// name goes.
const BESIDE: f32 = 0.04;
const ABOVE: f32 = 0.1;
/// Room beside a window you pass when stepping back.
const EDGE: f32 = 0.15;
/// How far you stay from a window behind you when you step back.
const BEHIND: f32 = 0.4;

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

    /// From a point to the nearest part of it.
    pub(crate) fn distance(&self, point: Vector3<f32>) -> f32 {
        let to = point - self.centre;
        let aside = (to.dot(self.right()).abs() - self.size[0] / 2.0).max(0.0);
        let above = (to.dot(self.up()).abs() - self.size[1] / 2.0).max(0.0);
        Vector3::new(aside, above, to.dot(self.normal())).magnitude()
    }

    /// How solid it is for an eye at `eye`: 1, down to 0 as you walk through it.
    pub fn solidity(&self, eye: Vector3<f32>, screen: &Screen) -> f32 {
        let near = self.distance(eye) * screen.pixel / self.pixel;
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

    /// The middle of it, or a point `x` and `y` half-widths and half-heights from there.
    fn point(&self, x: f32, y: f32) -> Vector3<f32> {
        self.centre + self.right() * (x * self.size[0] / 2.0) + self.up() * (y * self.size[1] / 2.0)
    }

    pub(crate) fn corners(&self) -> [Vector3<f32>; 4] {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| self.point(x, y))
    }

    /// Where someone at `from`, going to `to`, comes through it: how far along, 0 to 1.
    pub(crate) fn crossed(&self, from: Vector3<f32>, to: Vector3<f32>, room: f32) -> Option<f32> {
        let (a, b) = ((from - self.centre).dot(self.normal()), (to - self.centre).dot(self.normal()));
        if a * b >= 0.0 {
            return None;
        }
        let along = a / (a - b);
        let through = from + (to - from) * along - self.centre;
        let within = |axis: Vector3<f32>, side: f32| through.dot(axis).abs() <= side / 2.0 + room;
        (within(self.right(), self.size[0]) && within(self.up(), self.size[1])).then_some(along)
    }

    fn hidden_by(&self, other: &Window, eye: Vector3<f32>) -> bool {
        const SPOTS: [f32; 3] = [-0.97, 0.0, 0.97];
        SPOTS.iter().any(|x| SPOTS.iter().any(|y| other.crossed(eye, self.point(*x, *y), 0.0).is_some_and(|along| along < 0.99)))
    }

    /// Whether all of it shows from the front at `pose`, as small as from a step back, with
    /// nothing before it.
    pub fn seen_whole<'a>(&self, pose: &Pose, screen: &Screen, others: impl IntoIterator<Item = &'a Window>) -> bool {
        const NEAR: f32 = 0.02;
        let axes = pose.axes();
        let on_screen = |corner: Vector3<f32>| {
            let to = corner - pose.position;
            let depth = to.dot(pose.forward());
            let within = |axis: Vector3<f32>, i: usize| (to.dot(axis) / depth - screen.centre[i]).abs() <= screen.half[i] * (1.0 + NEAR);
            depth > 0.0 && within(axes.x, 0) && within(axes.y, 1)
        };
        let depth = (self.centre - pose.position).dot(pose.forward());
        !self.seen_from_behind(pose.position)
            && depth >= self.stood_back(screen) * (1.0 - NEAR)
            && self.corners().into_iter().all(on_screen)
            && !others.into_iter().any(|other| self.hidden_by(other, pose.position))
    }

    /// The least distance a step back keeps from it.
    fn stood_back(&self, screen: &Screen) -> f32 {
        (self.pixel / screen.pixel).max(self.size[1] / (2.0 * screen.half[1])) / STOOD_BACK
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

/// The end pose of stepping back from `windows`, all of them in view on `screens[on]`: level with
/// them, before their middle. `others` are never walked into. None without a window.
pub fn step_back(windows: &[Window], others: &[Window], screens: &[Screen], on: usize, family: Family) -> Option<Landing> {
    let pose = before_all(windows, others, &screens[on])?;
    let Family::Ground { floor, .. } = family else {
        return Some(Landing { pose, screen: on });
    };
    let lowest_eye = floor + EYE_CLEARANCE;
    if pose.position.y >= lowest_eye {
        return Some(Landing { pose, screen: on });
    }
    let screen = lowest(screens, on);
    let mut pose = before_all(windows, others, &screens[screen])?;
    pose.position.y = pose.position.y.max(lowest_eye);
    Some(Landing { pose, screen })
}

fn before_all(windows: &[Window], others: &[Window], screen: &Screen) -> Option<Pose> {
    let first = windows.first()?;
    let level = |v: Vector3<f32>| Vector3::new(v.x, 0.0, v.z);
    let facing = level(windows.iter().map(Window::normal).sum());
    let facing = if facing.magnitude() > 1e-3 { facing } else { first.normal() };
    let mut pose = Pose::facing(-facing, first.up());
    let points: Vec<Vector3<f32>> = windows.iter().flat_map(Window::corners).collect();
    let fit = Fit::new(&points, &pose, screen, [[BESIDE; 2], [ABOVE; 2]])?;
    let small = windows.iter().map(|w| fit.nearer(w.centre) + w.stood_back(screen));
    let away = small.fold(fit.away.max(0.0), f32::max);
    // From just off the windows straight back; what stands in that way stops you before it.
    let near = points.iter().map(|p| fit.nearer(*p)).fold(0.0, f32::max) + BEHIND;
    let (from, to) = (fit.eye(near), fit.eye(away + BEHIND));
    let stopped = others.iter().filter_map(|w| w.crossed(from, to, EDGE)).fold(1.0, f32::min);
    pose.position = fit.eye(near + (away + BEHIND - near) * stopped - BEHIND);
    Some(pose)
}

/// Where an eye turned like `pose` has all of some points in view: along a line, from `away` on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fit {
    about: Vector3<f32>,
    axes: Matrix3<f32>,
    /// Across and up: a point of the line, and how far it moves for each unit away.
    line: [(f32, f32); 2],
    /// How far towards the eye from the first point it has to be.
    pub away: f32,
}

impl Fit {
    /// `free` are the shares of the screen left free at the left and right, and below and above.
    pub fn new(points: &[Vector3<f32>], pose: &Pose, screen: &Screen, free: [[f32; 2]; 2]) -> Option<Self> {
        let mut fit = Self { about: *points.first()?, axes: pose.axes(), line: [(0.0, 0.0); 2], away: f32::MIN };
        let seen: Vec<[f32; 3]> = points.iter().map(|p| (fit.axes.transpose() * (p - fit.about)).into()).collect();
        for i in 0..2 {
            let whole = 2.0 * screen.half[i];
            let low = screen.centre[i] - screen.half[i] + whole * free[i][0];
            let high = screen.centre[i] + screen.half[i] - whole * free[i][1];
            // For an eye `d` towards you, a point is on the screen while the eye is between two
            // lines that part as `d` grows: the furthest lines of all points say where they have
            // parted.
            let least = seen.iter().map(|c| c[i] + high * c[2]).fold(f32::MIN, f32::max);
            let most = seen.iter().map(|c| c[i] + low * c[2]).fold(f32::MAX, f32::min);
            fit.line[i] = ((least + most) / 2.0, -(low + high) / 2.0);
            fit.away = fit.away.max((least - most) / (high - low));
        }
        Some(fit)
    }

    /// How far towards the eye a point is.
    pub fn nearer(&self, point: Vector3<f32>) -> f32 {
        (point - self.about).dot(self.axes.z)
    }

    pub fn eye(&self, away: f32) -> Vector3<f32> {
        let [x, y] = self.line.map(|(at, by)| at + by * away);
        self.about + self.axes * Vector3::new(x, y, away)
    }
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
