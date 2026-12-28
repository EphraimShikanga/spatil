//! Where something in your hands would go: what it joins, and when it lets go again.
//!
//! Distances are in radii of a square, like everything on the land.

use crate::village::{Address, Destination, PLACES, Square, Stand, Villages, apart};

/// How wide a place is: twice the tangent of half the turn to the next.
pub const WIDTH: f32 = 0.443_39;
/// A window joins a village when its middle is this near one of its places, and leaves it this far
/// from every one.
pub const JOINS: f32 = 0.6 * WIDTH;
pub const LEAVES: f32 = 1.1 * WIDTH;
/// The same for two windows on their own, from one to the other.
pub const MEETS: f32 = 1.0 * WIDTH;
pub const PARTS: f32 = 1.4 * WIDTH;
/// How far the ground of a square reaches: half way to the nearest another may be.
pub const GROUND: f32 = crate::village::APART / 2.0;
/// Two villages become one when a third of the width of their ground overlaps, and two again once
/// less than a fifth does.
pub const MERGES: f32 = GROUND * 4.0 / 3.0;
pub const SPLITS: f32 = GROUND * 1.6;
/// A village takes in a window on its own this near the middle of a square, and lets it go here.
pub const TAKES: f32 = 1.0;
pub const DROPS: f32 = 1.25;

/// Where a village in your hands would go.
#[derive(Debug, Clone, PartialEq)]
pub enum Ground<W> {
    /// On these squares, or the nearest clear ground.
    Clear(Vec<Square>),
    /// Into this village, near this point.
    Village(u32, [f32; 2]),
    /// On these squares, with a window that stands alone there.
    Around(W, Vec<Square>),
}

impl<W: Copy + PartialEq> Villages<W> {
    /// Where `held` would go from `at` on this floor, for someone who looks along `heading`. `was`
    /// is where it would have gone a moment ago: it takes a longer pull to leave than to join.
    pub fn put_down(&self, held: W, at: [f32; 2], floor: u8, heading: f32, was: Option<&Destination<W>>) -> Destination<W> {
        let into = |number: u32| match was {
            Some(Destination::Place(a)) if a.village == number => LEAVES,
            _ => JOINS,
        };
        let place = self
            .places()
            .filter(|a| a.floor == floor)
            .filter_map(|a| Some((a, apart(self.square_of(a)?.spot(a), at))))
            .filter(|(a, away)| *away <= into(a.village))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((address, _)) = place {
            return Destination::Place(self.room_near(held, address, at));
        }
        let beside = |window: W| match was {
            Some(Destination::Together { with, .. }) if *with == window => PARTS,
            _ => MEETS,
        };
        let other = self
            .alone()
            .iter()
            .filter(|(window, _)| *window != held)
            .map(|(window, stand)| (*window, stand, apart(stand.at, at)))
            .filter(|(window, _, away)| *away <= beside(*window))
            .min_by(|a, b| a.2.total_cmp(&b.2));
        match other {
            Some((with, stand, _)) => together(with, stand, at, floor),
            None => Destination::Alone(Stand { at, heading, floor }),
        }
    }

    /// `wanted`, unless a newcomer finds someone there: then the nearest free place in that
    /// building, or the next one. Those who are there already swap instead.
    fn room_near(&self, held: W, wanted: Address, at: [f32; 2]) -> Address {
        let lives_there = self.address_of(held).is_some_and(|a| a.village == wanted.village);
        if lives_there || self.at(wanted).is_none() {
            return wanted;
        }
        let away = |a: &Address| self.square_of(*a).map_or(f32::MAX, |s| apart(s.spot(*a), at));
        (0..PLACES)
            .map(|place| Address { place, ..wanted })
            .filter(|a| self.at(*a).is_none())
            .min_by(|a, b| away(a).total_cmp(&away(b)))
            .unwrap_or_else(|| self.next_free(wanted, &[wanted.floor]))
    }

    /// Where a village would go with its middle at `at`. `was` is the last answer.
    pub fn put_down_village(&self, number: u32, at: [f32; 2], heading: f32, was: Option<&Ground<W>>) -> Ground<W> {
        let squares = self.turned(number, at, heading);
        let away = |from: [f32; 2]| squares.iter().map(|s| s.distance(from)).fold(f32::MAX, f32::min);
        let village = self
            .villages()
            .iter()
            .filter(|v| v.number != number)
            .flat_map(|v| v.squares.iter().map(|s| (v.number, away(s.at))))
            .filter(|(other, away)| {
                let held = matches!(was, Some(Ground::Village(n, _)) if n == other);
                *away <= if held { SPLITS } else { MERGES }
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((other, _)) = village {
            return Ground::Village(other, at);
        }
        let window = self
            .alone()
            .iter()
            .map(|(window, stand)| (*window, away(stand.at)))
            .filter(|(window, away)| {
                let held = matches!(was, Some(Ground::Around(w, _)) if w == window);
                *away <= if held { DROPS } else { TAKES }
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match window {
            Some((window, _)) => Ground::Around(window, squares),
            None => Ground::Clear(squares),
        }
    }

    /// Puts a village down there. False leaves everything as it was.
    pub fn settle_village(&mut self, number: u32, to: &Ground<W>) -> bool {
        match to {
            Ground::Clear(squares) => self.move_village(number, squares),
            Ground::Village(stays, near) => self.join(*stays, number, *near),
            Ground::Around(window, squares) => {
                let Some(stand) = self.stand_of(*window) else { return false };
                let mut after = self.clone();
                after.close(*window);
                if !after.move_village(number, squares) {
                    return false;
                }
                let nearest = after
                    .places()
                    .filter(|a| a.village == number && a.floor == stand.floor && after.at(*a).is_none())
                    .filter_map(|a| Some((a, apart(after.square_of(a)?.spot(a), stand.at))))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(a, _)| a);
                let first = Address { village: number, building: 1, floor: stand.floor, place: PLACES / 2 };
                let to = nearest.unwrap_or_else(|| after.next_free(first, &[stand.floor]));
                *self = after;
                self.settle(*window, Destination::Place(to))
            }
        }
    }
}

/// Beside a window on its own, which stays where it is: on the side it was brought to.
pub fn together<W: Copy>(with: W, stand: &Stand, at: [f32; 2], floor: u8) -> Destination<W> {
    let square = Square::facing(stand.at, stand.heading);
    let away = |place: u8| apart(square.spot(Address { village: 0, building: 1, floor, place }), at);
    // To the right when it is brought from straight ahead, as a new window goes.
    let place = [2, 0, 1]
        .into_iter()
        .filter(|place| floor != stand.floor || *place != PLACES / 2)
        .min_by(|a, b| away(*a).total_cmp(&away(*b)))
        .unwrap_or(2);
    Destination::Together { with, square, floor, place }
}

#[cfg(test)]
#[path = "tests/placing.rs"]
mod tests;
