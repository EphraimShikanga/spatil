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

fn mix(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum From {
    /// On the glass, a little towards this side of where it will be.
    Beside([f32; 2]),
    Place(Drawn),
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

    /// Full size from the start, for who wants less motion.
    pub fn in_place(length: f32) -> Self {
        Self::new(From::Nowhere, length)
    }

    fn new(from: From, length: f32) -> Self {
        Self { from, length: length.max(1e-3), elapsed: 0.0, size: None }
    }

    pub fn tick(&mut self, dt: f32) {
        self.elapsed += dt.max(0.0);
    }

    fn share(&self) -> f32 {
        (self.elapsed / self.length).clamp(0.0, 1.0)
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
        self.elapsed < self.length || self.size.is_some_and(|size| self.elapsed - size.since < size.length)
    }

    /// Its app has had time to find its size.
    pub fn over_and_done(&self) -> bool {
        !self.grows() && self.elapsed >= FINDS_SIZE_S
    }

    /// Where it is now, on its way to `end`.
    pub fn at(&mut self, end: &Drawn) -> Drawn {
        let size = self.size_towards(end.size);
        let (share, eased) = (self.share(), self.eased(self.share()));
        let (centre, rotation) = match self.from {
            From::Beside([x, y]) => {
                let aside = Vector3::new(x * end.size[0], y * end.size[1], 0.0) * ASIDE * (1.0 - eased);
                (end.centre + end.rotation.rotate_vector(aside), end.rotation)
            }
            From::Place(place) => (place.centre + (end.centre - place.centre) * eased, place.rotation.slerp(end.rotation, eased)),
            From::Nowhere => (end.centre, end.rotation),
        };
        let solid = match self.from {
            From::Nowhere => share,
            _ => (share / SOLID_AFTER).min(1.0),
        };
        Drawn { centre, rotation, size, opacity: end.opacity * solid }
    }

    fn size_towards(&mut self, to: [f32; 2]) -> [f32; 2] {
        let first = match self.from {
            From::Beside(_) => to.map(|side| side * STARTS_AT),
            From::Place(place) => place.size.map(|side| side * STARTS_AT),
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
