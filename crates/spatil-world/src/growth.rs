//! How a window opens: it grows over what was on the glass, or out of its place in the world.

use cgmath::{InnerSpace, Quaternion, Rotation, Vector3};

use crate::animation::Easing;
use crate::body::Pose;

/// How large it starts, as a share of its full size.
pub const STARTS_AT: f32 = 0.9;
/// How far towards the side its place is on it starts, as a share of its size.
const ASIDE: f32 = 0.04;
/// It is solid after this share of the time.
const SOLID_AFTER: f32 = 0.4;
/// How long it takes to follow, in seconds, when its app draws another size.
const FOLLOWS_S: f32 = 0.12;
/// How long after it began an app may still find its size, in seconds.
const FINDS_SIZE_S: f32 = 2.0;

/// Something flat, and where it is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drawn {
    pub centre: Vector3<f32>,
    pub rotation: Quaternion<f32>,
    pub size: [f32; 2],
    pub opacity: f32,
}

impl Drawn {
    /// The same for the eye, after you moved from one pose to another.
    pub fn carried(&self, from: &Pose, to: &Pose) -> Self {
        let turn = to.rotation() * from.rotation().normalize().conjugate();
        Self { centre: to.position + turn.rotate_vector(self.centre - from.position), rotation: turn * self.rotation, ..*self }
    }
}

impl Drawn {
    /// Part of the way to another.
    pub fn towards(&self, to: &Self, share: f32) -> Self {
        Self {
            centre: self.centre + (to.centre - self.centre) * share,
            rotation: self.rotation.slerp(to.rotation, share),
            size: mix(self.size, to.size, share),
            opacity: self.opacity + (to.opacity - self.opacity) * share,
        }
    }
}

fn mix(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum From {
    /// On the glass, a little towards this side of where it will be.
    Beside([f32; 2]),
    Place(Drawn),
    /// On the glass too, as something this large, so far right and up of where it will be.
    Spot { away: [f32; 2], size: [f32; 2] },
    /// It only appears.
    Nowhere,
}

/// From one size to another; starts over from what is drawn when there is another to reach.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Size {
    from: [f32; 2],
    to: [f32; 2],
    since: f32,
    length: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Growth {
    from: From,
    length: f32,
    elapsed: f32,
    size: Option<Size>,
    /// From when to when it becomes solid.
    solid: [f32; 2],
}

impl Growth {
    /// Over what is on the glass. `towards` is where its place is from there, right and up.
    pub fn over(towards: [f32; 2], length: f32) -> Self {
        let far = towards[0].hypot(towards[1]).max(1.0);
        Self::new(From::Beside(towards.map(|v| v / far)), length)
    }

    pub fn out_of(place: Drawn, length: f32) -> Self {
        Self::new(From::Place(place), length)
    }

    /// Out of something small on the glass, whose middle is so far right and up of its own.
    pub fn out_of_spot(away: [f32; 2], size: [f32; 2], length: f32) -> Self {
        Self::new(From::Spot { away, size }, length)
    }

    /// Full size from the start, for who wants less motion.
    pub fn in_place(length: f32) -> Self {
        Self { solid: [0.0, length.max(1e-3)], ..Self::new(From::Nowhere, length) }
    }

    fn new(from: From, length: f32) -> Self {
        let length = length.max(1e-3);
        Self { from, length, elapsed: 0.0, size: None, solid: [0.0, length * SOLID_AFTER] }
    }

    /// The same way on for what takes its place, which appears in it from now, over so many seconds.
    pub fn handed_on(&self, appears: f32) -> Self {
        let elapsed = self.elapsed.min(self.length);
        Self { elapsed, solid: [elapsed, elapsed + appears.max(1e-3)], ..*self }
    }

    pub fn tick(&mut self, dt: f32) {
        self.elapsed += dt.max(0.0);
    }

    fn eased(&self, t: f32) -> f32 {
        match self.from {
            // As the trip there goes.
            From::Place(_) => t * t * (3.0 - 2.0 * t),
            _ => Easing::EaseOutCubic.apply(t),
        }
    }

    /// It moves or grows still.
    pub fn grows(&self) -> bool {
        self.elapsed < self.length || self.elapsed < self.solid[1] || self.size.is_some_and(|size| self.elapsed - size.since < size.length)
    }

    /// Its app has had time to find its size.
    pub fn over_and_done(&self) -> bool {
        !self.grows() && self.elapsed >= FINDS_SIZE_S
    }

    /// How long until it is `over_and_done`, in seconds; it doesn't grow any more.
    pub fn finds_size_for(&self) -> f32 {
        (FINDS_SIZE_S - self.elapsed).max(0.0)
    }

    /// How much of the way it has come.
    pub fn eased_share(&self) -> f32 {
        self.eased((self.elapsed / self.length).clamp(0.0, 1.0))
    }

    /// Where it is now, on its way to `end`.
    pub fn at(&mut self, end: &Drawn) -> Drawn {
        let size = self.size_towards(end.size);
        let eased = self.eased_share();
        let (centre, rotation) = match self.from {
            From::Beside([x, y]) => {
                let aside = Vector3::new(x * end.size[0], y * end.size[1], 0.0) * ASIDE * (1.0 - eased);
                (end.centre + end.rotation.rotate_vector(aside), end.rotation)
            }
            From::Place(place) => (place.centre + (end.centre - place.centre) * eased, place.rotation.slerp(end.rotation, eased)),
            From::Spot { away: [x, y], .. } => (end.centre + end.rotation.rotate_vector(Vector3::new(x, y, 0.0)) * (1.0 - eased), end.rotation),
            From::Nowhere => (end.centre, end.rotation),
        };
        let [from, to] = self.solid;
        let solid = ((self.elapsed - from) / (to - from)).clamp(0.0, 1.0);
        Drawn { centre, rotation, size, opacity: end.opacity * solid }
    }

    fn size_towards(&mut self, to: [f32; 2]) -> [f32; 2] {
        let first = match self.from {
            From::Beside(_) => to.map(|side| side * STARTS_AT),
            From::Place(place) => place.size.map(|side| side * STARTS_AT),
            From::Spot { size, .. } => size,
            From::Nowhere => to,
        };
        let size = self.size.unwrap_or(Size { from: first, to, since: 0.0, length: self.length });
        let now = self.drawn(&size);
        let size = match (size.to == to, self.from) {
            (true, _) => size,
            (false, From::Nowhere) => Size { from: to, to, ..size },
            (false, _) => Size { from: now, to, since: self.elapsed, length: (self.length - self.elapsed).max(FOLLOWS_S) },
        };
        self.size = Some(size);
        self.drawn(&size)
    }

    fn drawn(&self, size: &Size) -> [f32; 2] {
        mix(size.from, size.to, self.eased(((self.elapsed - size.since) / size.length).clamp(0.0, 1.0)))
    }
}

#[cfg(test)]
#[path = "tests/growth.rs"]
mod tests;
