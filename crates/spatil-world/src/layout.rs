//! Where an address is in the world, for these monitors and this kind of world.

use std::f32::consts::FRAC_PI_2;

use cgmath::{InnerSpace, Vector3, Zero};

use crate::body::{FLOOR_GAP, Family, Pose};
use crate::landing::{Screen, Window};
use crate::village::{Address, Destination, FLOORS, Square, Villages};

/// Between two neighbours on a floor.
pub const TURN: f32 = 25.0 * std::f32::consts::PI / 180.0;
/// Between two windows as wide as their places.
const GAP: f32 = 0.08;
/// A dragged window's middle goes this far past the line between two floors, in floors, before
/// it changes to the other.
const STICKY: f32 = 0.06;
/// How far off the way you threw it a window may settle.
const THROWN_WITHIN: f32 = 60.0 * std::f32::consts::PI / 180.0;
/// A thrown window this near a place is already there.
const HERE: f32 = 0.02;

/// Lengths in world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// The main monitor.
    pub main: [f32; 2],
    /// From one floor to the next: the tallest monitor.
    pub storey: f32,
    /// From where you stand to a window on the main monitor, at its real size.
    pub distance: f32,
    pub family: Family,
}

/// One place: the middle of it at the foot of a window, facing whoever stands there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Site {
    pub foot: Vector3<f32>,
    pub heading: f32,
}

impl Site {
    pub fn pose(&self) -> Pose {
        Pose::new(self.foot, self.heading, 0.0)
    }
}

fn ahead(heading: f32) -> Vector3<f32> {
    Vector3::new(-heading.sin(), 0.0, -heading.cos())
}

impl Layout {
    /// From the middle of a square to its windows.
    pub fn radius(&self) -> f32 {
        (self.main[0] + GAP) / 2.0 / (TURN / 2.0).tan()
    }

    /// How wide a place is, with its share of the gap on each side.
    pub fn place_width(&self) -> f32 {
        self.main[0] + GAP
    }

    pub fn middle(&self, square: &Square) -> Vector3<f32> {
        let [x, z] = square.at;
        Vector3::new(x, 0.0, z) * self.radius()
    }

    pub fn on_land(&self, point: Vector3<f32>) -> [f32; 2] {
        [point.x / self.radius(), point.z / self.radius()]
    }

    pub fn site(&self, square: &Square, address: Address) -> Site {
        let heading = square.heading - address.side() as f32 * FRAC_PI_2 + (1.0 - address.place as f32) * TURN;
        let foot = self.middle(square) + ahead(heading) * self.radius();
        Site { foot: Vector3::new(foot.x, self.foot(address.floor), foot.z), heading }
    }

    /// The bottom edge of a window as tall as the main monitor, on this floor.
    pub fn foot(&self, floor: u8) -> f32 {
        let ground = match self.family {
            Family::Ground { floor, .. } => floor + FLOOR_GAP,
            Family::Open => -self.main[1] / 2.0,
        };
        ground + floor as f32 * self.storey
    }

    /// A window of this size there, drawn smaller if it is larger than the place.
    pub fn window(&self, site: &Site, size: [f32; 2], pixel: f32) -> Window {
        let fit = (self.main[0] / size[0].max(1e-6)).min(self.storey / size[1].max(1e-6)).min(1.0);
        let size = size.map(|side| side * fit);
        let rise = match self.family {
            Family::Ground { .. } => size[1] / 2.0,
            Family::Open => self.main[1] / 2.0,
        };
        Window {
            centre: site.foot + Vector3::unit_y() * rise,
            rotation: site.pose().rotation(),
            size,
            pixel: pixel * fit,
        }
    }

    /// Which floor's windows are at this height.
    pub fn floor_at(&self, height: f32) -> u8 {
        self.floors_up(height).floor().clamp(0.0, (FLOORS - 1) as f32) as u8
    }

    /// The same for a window being moved from `was`: the line between two floors is sticky.
    pub fn floor_from(&self, height: f32, was: u8) -> u8 {
        let up = self.floors_up(height);
        let nearest = self.floor_at(height);
        let line = nearest.max(was) as f32;
        if nearest.abs_diff(was) == 1 && (up - line).abs() < STICKY { was } else { nearest }
    }

    fn floors_up(&self, height: f32) -> f32 {
        (height - self.foot(0)) / self.storey.max(1e-3)
    }

    /// The floors these screens show someone whose eye is at `height`, the one on `on` first.
    /// Only the ground, unless one is above another.
    pub fn floors_shown(&self, screens: &[Screen], on: usize, height: f32) -> Vec<u8> {
        let level = |s: &Screen| (s.centre[1] * self.distance / self.storey.max(1e-3)).round() as i32;
        let levels: Vec<i32> = screens.get(on).into_iter().chain(screens).map(level).collect();
        if levels.iter().all(|l| *l == levels[0]) {
            return vec![0];
        }
        let mut floors: Vec<u8> = Vec::new();
        for level in levels {
            let floor = (self.floor_at(height) as i32 + level).clamp(0, FLOORS as i32 - 1) as u8;
            if !floors.contains(&floor) {
                floors.push(floor);
            }
        }
        floors
    }

    /// The place of `village` on this floor nearest `point`.
    pub fn nearest_in<W: Copy + PartialEq>(
        &self,
        villages: &Villages<W>,
        village: u32,
        point: Vector3<f32>,
        floor: u8,
    ) -> Option<Address> {
        villages
            .places()
            .filter(|a| a.village == village && a.floor == floor)
            .filter_map(|a| {
                let foot = self.site(&villages.square_of(a)?, a).foot;
                Some((a, (foot.x - point.x).hypot(foot.z - point.z)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(a, _)| a)
    }

    /// The square whose first building has its middle place at `point`, facing someone who looks
    /// along `heading`.
    pub fn square_facing(&self, point: Vector3<f32>, heading: f32) -> Square {
        Square { at: self.on_land(point - ahead(heading) * self.radius()), heading }
    }

    /// The place nearest `point`, taken or not. In empty land, a new village there.
    pub fn put_down<W: Copy + PartialEq>(
        &self,
        villages: &Villages<W>,
        point: Vector3<f32>,
        floor: u8,
        heading: f32,
    ) -> Destination {
        let village = villages.standing_in(self.on_land(point));
        match village.and_then(|number| self.nearest_in(villages, number, point, floor)) {
            Some(address) => Destination::Place(address),
            None => Destination::Land { square: self.square_facing(point, heading), floor, number: None },
        }
    }

    /// The place nearest a window of this `size` at `point` with no window but `own`; towards
    /// `thrown`, if there is one.
    pub fn nearest_free<W: Copy + PartialEq>(
        &self,
        villages: &Villages<W>,
        point: Vector3<f32>,
        size: [f32; 2],
        own: Option<W>,
        thrown: Option<Vector3<f32>>,
    ) -> Option<Address> {
        villages
            .places()
            .filter(|a| villages.at(*a).is_none_or(|w| Some(w) == own))
            .filter_map(|a| {
                let site = self.site(&villages.square_of(a)?, a);
                let to = self.window(&site, size, 1.0).centre - point;
                let along = thrown.is_none_or(|way| {
                    !way.is_zero() && to.magnitude() > HERE && way.normalize().dot(to.normalize()) >= THROWN_WITHIN.cos()
                });
                along.then_some((a, to.magnitude()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(a, _)| a)
    }
}

#[cfg(test)]
#[path = "tests/layout.rs"]
mod tests;
