//! You, standing in the world: where you are, which way you look, and how you walk.

use cgmath::{EuclideanSpace, InnerSpace, Matrix3, Point3, Quaternion, Rad, Vector3, Zero};
pub use spatil_config::Travel;

use crate::camera::Camera;
use crate::landing::Window;
use crate::spring::critical_spring_step_scalar;
use crate::trip::{FLIGHT_S, Speed, Trip, wrap};

/// Just short of straight up and down, where a level horizon stops having a direction.
pub const PITCH_LIMIT: f32 = 85.0 * std::f32::consts::PI / 180.0;
/// Between the floor and the bottom edge of a window standing on it.
pub const FLOOR_GAP: f32 = 0.04;
/// How fast a step is walked off, per second.
const STRIDE: f32 = 14.0;
/// What's left of a step that isn't worth walking.
const STILL: f32 = 1e-4;
/// Stiffness of the way back to eye height.
const SETTLE: f32 = 40.0;
/// Already there: no trip for less than this.
const SAME_PLACE: f32 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Family {
    /// You walk, with your eye at the height `eye`.
    Ground { floor: f32, eye: f32 },
    /// You fly where you look.
    Open,
}

impl Family {
    /// Eye height is the middle of a window as tall as the main monitor, standing on the floor.
    pub fn ground(floor: f32, main_monitor_height: f32) -> Self {
        Self::Ground { floor, eye: floor + FLOOR_GAP + main_monitor_height / 2.0 }
    }

    pub fn eye_height(&self) -> f32 {
        match self {
            Self::Ground { eye, .. } => *eye,
            Self::Open => 0.0,
        }
    }
}

/// Heading 0 looks along -Z and grows to the left; pitch grows upwards. Both in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub position: Vector3<f32>,
    pub heading: f32,
    pub pitch: f32,
}

impl Pose {
    pub fn new(position: Vector3<f32>, heading: f32, pitch: f32) -> Self {
        Self { position, heading, pitch: pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT) }
    }

    /// At the origin, looking along `direction`. `up` settles the heading when that is vertical.
    pub fn facing(direction: Vector3<f32>, up: Vector3<f32>) -> Self {
        let d = direction.normalize();
        let flat = if d.x.hypot(d.z) > 1e-3 { -d } else { up * d.y.signum() };
        Self::new(Vector3::zero(), flat.x.atan2(flat.z), d.y.clamp(-1.0, 1.0).asin())
    }

    /// Right, up and backwards.
    pub fn axes(&self) -> Matrix3<f32> {
        Matrix3::from_angle_y(Rad(self.heading)) * Matrix3::from_angle_x(Rad(self.pitch))
    }

    /// The rotation of a window that looks straight back at you.
    pub fn rotation(&self) -> Quaternion<f32> {
        self.axes().into()
    }

    pub fn forward(&self) -> Vector3<f32> {
        -self.axes().z
    }

    /// Towards a point (x right, y up) on the plane one unit ahead; not normalized.
    pub fn through(&self, ahead: [f32; 2]) -> Vector3<f32> {
        self.axes() * Vector3::new(ahead[0], ahead[1], -1.0)
    }

    /// The same place, turned until `point` lies through `ahead`.
    pub fn turned_to(&self, point: Vector3<f32>, ahead: [f32; 2]) -> Self {
        let to = point - self.position;
        if to.magnitude2() < 1e-8 {
            return *self;
        }
        let to = to.normalize();
        let [x, y] = ahead;
        let rise = to.y * (1.0 + x * x + y * y).sqrt() / (1.0 + y * y).sqrt();
        let pitch = (rise.clamp(-1.0, 1.0).asin() - y.atan()).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        let ray = Matrix3::from_angle_x(Rad(pitch)) * Vector3::new(x, y, -1.0);
        let heading = if to.x.hypot(to.z) > 1e-3 { wrap(to.x.atan2(to.z) - ray.x.atan2(ray.z)) } else { self.heading };
        Self { position: self.position, heading, pitch }
    }

    /// Puts the camera's eye here, its target `working_distance` ahead.
    pub fn aim(&self, camera: &mut Camera, working_distance: f32) {
        camera.eye = Point3::from_vec(self.position);
        camera.target = camera.eye + self.forward() * working_distance;
        camera.up = Vector3::unit_y();
    }

    pub fn close_to(&self, other: &Self) -> bool {
        (self.position - other.position).magnitude() < SAME_PLACE
            && wrap(self.heading - other.heading).abs() < SAME_PLACE
            && (self.pitch - other.pitch).abs() < SAME_PLACE
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// In front of a window.
    Arrived,
    /// In the open.
    Standing,
    /// Looking around and walking, with the world modifier held.
    Travelling,
    /// On the way to a place.
    Landing,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Arrived => "arrived",
            Self::Standing => "standing",
            Self::Travelling => "travelling",
            Self::Landing => "landing",
        }
    }
}

/// Somewhere to come back to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub pose: Pose,
    /// The window it is the front of.
    pub window: Option<u32>,
}

/// How far, or how fast, to walk. Forward is through `ahead` on the plane one unit ahead.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Walk {
    pub forward: f32,
    pub right: f32,
    pub ahead: [f32; 2],
}

#[derive(Debug, Clone, Copy)]
pub struct Body {
    pose: Pose,
    state: State,
    /// The window you stand at.
    at: Option<u32>,
    /// On the way, and to which window.
    trip: Option<(Trip, Option<u32>)>,
    /// Steps taken but not yet walked.
    stride: Vector3<f32>,
    /// Turns asked for in one go but not yet made: heading and pitch.
    turning: [f32; 2],
    speed: Speed,
    /// On the way back to eye height, at this many units per second.
    settling: Option<f32>,
    /// How long a flight takes, in seconds.
    flight: f32,
}

impl Body {
    pub fn new(pose: Pose) -> Self {
        Self {
            pose,
            state: State::Standing,
            at: None,
            trip: None,
            stride: Vector3::zero(),
            turning: [0.0; 2],
            speed: Speed::ZERO,
            settling: None,
            flight: FLIGHT_S,
        }
    }

    pub fn set_flight(&mut self, seconds: f32) {
        self.flight = seconds;
    }

    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Where you are, or where you're on the way to.
    pub fn place(&self) -> Place {
        match &self.trip {
            Some((trip, window)) => Place { pose: *trip.to(), window: *window },
            None => Place { pose: self.pose, window: self.at },
        }
    }

    pub fn moving(&self) -> bool {
        self.trip.is_some() || self.stride != Vector3::zero() || self.turning != [0.0; 2] || self.settling.is_some()
    }

    /// How much of the view a fade covers, 0 to 1.
    pub fn veil(&self) -> f32 {
        self.trip.as_ref().map_or(0.0, |(trip, _)| trip.veil())
    }

    /// Travels to the front of `window`, which goes by `id`.
    pub fn land(&mut self, pose: Pose, window: &Window, id: u32, travel: Travel) {
        self.set_out(Place { pose, window: Some(id) }, Some(window), travel);
    }

    pub fn go(&mut self, place: Place, travel: Travel) {
        self.set_out(place, None, travel);
    }

    /// Turns to face `point` without taking a step.
    pub fn look_at(&mut self, point: Vector3<f32>, ahead: [f32; 2], travel: Travel) {
        let pose = self.pose.turned_to(point, ahead);
        self.set_out(place_here(pose), None, travel);
    }

    /// Level, straight ahead, at eye height.
    pub fn reset(&mut self, family: Family, travel: Travel) {
        let from = self.place().pose;
        let position = Vector3::new(from.position.x, family.eye_height(), from.position.z);
        self.set_out(place_here(Pose::new(position, from.heading, 0.0)), None, travel);
    }

    /// Skips whatever is left of the trip.
    pub fn stand_at(&mut self, place: Place) {
        *self = Self { flight: self.flight, ..Self::new(place.pose) };
        self.arrive_at(place.window);
    }

    fn set_out(&mut self, place: Place, around: Option<&Window>, travel: Travel) {
        if let Some((trip, window)) = &mut self.trip
            && trip.to().close_to(&place.pose)
        {
            *window = place.window;
            return;
        }
        let (veil, speed) = (self.veil(), self.speed);
        self.stand_at(place_here(self.pose));
        if self.pose.close_to(&place.pose) && veil == 0.0 {
            self.stand_at(place);
            return;
        }
        let trip = match travel {
            Travel::Fly => Trip::fly(self.pose, place.pose, speed, around, self.flight),
            Travel::Fade => Trip::fade(self.pose, place.pose, veil),
        };
        self.trip = Some((trip, place.window));
        self.speed = speed;
        self.state = State::Landing;
    }

    pub fn set_travelling(&mut self, travelling: bool) {
        if travelling {
            self.interrupt();
            self.state = State::Travelling;
        } else if self.state == State::Travelling {
            self.state = State::Standing;
        }
    }

    /// Turns at once, by radians to the right and up.
    pub fn look(&mut self, right: f32, up: f32) {
        self.interrupt();
        self.turn(-right, up);
    }

    /// Turns by one eased step.
    pub fn look_step(&mut self, right: f32, up: f32) {
        self.interrupt();
        self.turning[0] -= right;
        self.turning[1] += up;
    }

    /// Takes a step of so many world units.
    pub fn walk(&mut self, by: Walk, family: Family) {
        self.interrupt();
        self.stride += self.direction(by, family);
        self.start_settling(family);
    }

    /// Goes up by `by`, or to the eye height of `family` where there is one.
    pub fn rise(&mut self, by: f32, family: Family) {
        self.interrupt();
        match family {
            Family::Ground { .. } => self.start_settling(family),
            Family::Open => self.stride.y += by,
        }
    }

    /// The window you're at went elsewhere without you.
    pub fn stay_behind(&mut self) {
        self.interrupt();
    }

    /// A step or a look leaves the window, or the trip, you were on.
    fn interrupt(&mut self) {
        if self.trip.take().is_some() {
            self.speed = Speed::ZERO;
        }
        self.at = None;
        if self.state != State::Travelling {
            self.state = State::Standing;
        }
    }

    fn arrive_at(&mut self, window: Option<u32>) {
        self.at = window;
        self.state = if window.is_some() { State::Arrived } else { State::Standing };
    }

    /// Comes back to eye height, where there is one.
    pub fn start_settling(&mut self, family: Family) {
        if self.settling.is_none() && matches!(family, Family::Ground { .. }) {
            self.settling = Some(0.0);
        }
    }

    fn turn(&mut self, heading: f32, pitch: f32) {
        self.pose.heading = wrap(self.pose.heading + heading);
        self.pose.pitch = (self.pose.pitch + pitch).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    fn direction(&self, walk: Walk, family: Family) -> Vector3<f32> {
        let ahead = self.pose.through(walk.ahead);
        let level = |v: Vector3<f32>| Vector3::new(v.x, 0.0, v.z);
        let forward = match family {
            Family::Open => ahead,
            // Looking almost straight up or down still walks the way you're headed.
            Family::Ground { .. } if level(ahead).magnitude() < 0.05 => Pose { pitch: 0.0, ..self.pose }.forward(),
            Family::Ground { .. } => level(ahead),
        }
        .normalize();
        let right = level(self.pose.axes().x).normalize();
        forward * walk.forward + right * walk.right
    }

    /// `held` is how fast the walking keys ask you to go, in units per second.
    pub fn tick(&mut self, dt: f32, held: Walk, family: Family) {
        if dt <= 0.0 {
            return;
        }
        let before = self.pose;
        if let Some((trip, window)) = &mut self.trip {
            trip.advance(dt);
            self.pose = trip.pose();
            if trip.done() {
                let window = *window;
                self.trip = None;
                self.arrive_at(window);
                self.speed = Speed::ZERO;
                self.pose.heading = wrap(self.pose.heading);
                return;
            }
            self.speed = Speed::between(&before, &self.pose, dt);
            return;
        }
        let left = (-STRIDE * dt).exp();
        let velocity = if held.forward == 0.0 && held.right == 0.0 {
            Vector3::zero()
        } else {
            self.interrupt();
            self.start_settling(family);
            self.direction(held, family)
        };
        let ahead = velocity / STRIDE;
        let owed = ahead + (self.stride - ahead) * left;
        self.pose.position += velocity * dt + self.stride - owed;
        self.stride = owed;
        if velocity == Vector3::zero() && self.stride.magnitude() < STILL {
            self.pose.position += self.stride;
            self.stride = Vector3::zero();
        }
        let [heading, pitch] = self.turning;
        if self.turning != [0.0; 2] {
            let rest = heading.abs().max(pitch.abs()) < STILL;
            let share = if rest { 1.0 } else { 1.0 - left };
            self.turn(heading * share, pitch * share);
            self.turning = if rest { [0.0; 2] } else { [heading * left, pitch * left] };
        }
        self.settle(dt, family);
        self.speed = Speed { position: (self.pose.position - before.position) / dt, ..Speed::ZERO };
    }

    fn settle(&mut self, dt: f32, family: Family) {
        let (Some(speed), Family::Ground { eye, .. }) = (self.settling, family) else {
            self.settling = None;
            return;
        };
        let (y, speed) = critical_spring_step_scalar(self.pose.position.y, speed, eye, SETTLE, dt);
        let there = (y - eye).abs() < STILL && speed.abs() < 1e-2;
        self.pose.position.y = if there { eye } else { y };
        self.settling = (!there).then_some(speed);
    }
}

fn place_here(pose: Pose) -> Place {
    Place { pose, window: None }
}

#[cfg(test)]
#[path = "tests/body.rs"]
mod tests;
