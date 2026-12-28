//! Where something in your hands would go: what it joins, and when it lets go again.
//!
//! Distances are in radii of a square, like everything on the land.

use std::collections::BTreeSet;

use crate::village::{Address, Destination, PLACES, Square, Stand, Villages, apart};

/// How wide a place is: twice the tangent of half the turn to the next.
pub const WIDTH: f32 = 0.443_39;
/// A window this near its place is where your hand is. Beyond it, it stays behind by this much of
/// the way, as if on elastic.
const LOOSE: f32 = 0.3 * WIDTH;
const STAYS: f32 = 0.55;

/// How large a village is while you carry it.
pub const MODEL: f32 = 1.0 / 3.0;

/// How near things join, and how far they let go again. The first four are in widths of a place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distances {
    /// From a window's middle to a place of a village.
    pub join: f32,
    /// From every place of the village it is in.
    pub leave: f32,
    /// Between two windows on their own.
    pub pair: f32,
    pub unpair: f32,
    /// How large the circle round a village's windows is: 1 just holds them.
    pub circle: f32,
    /// How much of the smaller circle's width lies in the other when two villages become one, and
    /// when they are two again. Below 0 they are apart by that much.
    pub merge: f32,
    pub split: f32,
}

impl Default for Distances {
    fn default() -> Self {
        Self { join: 0.6, leave: 1.1, pair: 1.0, unpair: 1.4, circle: 1.2, merge: 0.15, split: 0.0 }
    }
}

/// The ground under the windows round one square.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    pub at: [f32; 2],
    pub radius: f32,
}

impl Circle {
    /// Round windows with their middles at these spots.
    fn round(spots: &[[f32; 2]], size: f32) -> Option<Self> {
        let count = spots.len() as f32;
        let at = spots.iter().fold([0.0, 0.0], |[x, z], s| [x + s[0] / count, z + s[1] / count]);
        let furthest = spots.iter().map(|s| apart(*s, at)).reduce(f32::max)?;
        Some(Self { at, radius: (furthest + WIDTH / 2.0) * size })
    }

    pub fn has(&self, at: [f32; 2]) -> bool {
        apart(self.at, at) < self.radius
    }

    /// How much of the smaller one's width lies in the other; below 0 it is the gap between them.
    pub fn overlap(&self, other: &Self) -> f32 {
        (self.radius + other.radius - apart(self.at, other.at)) / (2.0 * self.radius.min(other.radius))
    }
}

pub fn overlap(some: &[Circle], others: &[Circle]) -> f32 {
    some.iter().flat_map(|a| others.iter().map(|b| a.overlap(b))).fold(f32::MIN, f32::max)
}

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
    pub fn put_down(&self, held: W, at: [f32; 2], floor: u8, heading: f32, was: Option<&Destination<W>>, by: &Distances) -> Destination<W> {
        let into = |number: u32| match was {
            Some(Destination::Place(a)) if a.village == number => by.leave * WIDTH,
            _ => by.join * WIDTH,
        };
        let beside = |window: W| match was {
            Some(Destination::Together { with, .. }) if *with == window => by.unpair * WIDTH,
            _ => by.pair * WIDTH,
        };
        self.joining(held, at, floor, into, beside).map_or(Destination::Alone(Stand { at, heading, floor }), |(to, _)| to)
    }

    /// What `held` would join if you brought it a little nearer, and how near it is: 0 where it
    /// would let go, 1 where it joins.
    pub fn coming_near(&self, held: W, at: [f32; 2], floor: u8, by: &Distances) -> Option<(Destination<W>, f32)> {
        let (to, away) = self.joining(held, at, floor, |_| by.leave * WIDTH, |_| by.unpair * WIDTH)?;
        let alone = matches!(to, Destination::Together { .. });
        let [joins, leaves] = if alone { [by.pair, by.unpair] } else { [by.join, by.leave] }.map(|w| w * WIDTH);
        Some((to, ((leaves - away) / (leaves - joins)).clamp(0.0, 1.0)))
    }

    /// How everyone would stand with `held` put there, and where that is.
    pub fn landing(&self, held: W, to: Destination<W>) -> Option<(Self, Stand)> {
        let mut after = self.clone();
        after.settle(held, to);
        let stand = match after.address_of(held) {
            Some(a) => {
                let square = after.square_of(a)?;
                Stand { at: square.spot(a), heading: square.heading_to(a), floor: a.floor }
            }
            None => after.stand_of(held)?,
        };
        Some((after, stand))
    }

    /// From there to the nearest other place on the same floor of its village.
    pub fn next_place(&self, address: Address, at: [f32; 2]) -> f32 {
        self.places()
            .filter(|a| a.village == address.village && a.floor == address.floor && *a != address)
            .filter_map(|a| Some(apart(self.square_of(a)?.spot(a), at)))
            .fold(f32::MAX, f32::min)
    }

    /// What `held` joins from there, and how far it is from what caught it.
    fn joining(
        &self,
        held: W,
        at: [f32; 2],
        floor: u8,
        into: impl Fn(u32) -> f32,
        beside: impl Fn(W) -> f32,
    ) -> Option<(Destination<W>, f32)> {
        let place = self
            .places()
            .filter(|a| a.floor == floor)
            .filter_map(|a| Some((a, apart(self.square_of(a)?.spot(a), at))))
            .filter(|(a, away)| *away <= into(a.village))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((address, away)) = place {
            return Some((Destination::Place(self.room_near(held, address, at)), away));
        }
        let other = self
            .alone()
            .iter()
            .filter(|(window, _)| *window != held)
            .map(|(window, stand)| (*window, stand, apart(stand.at, at)))
            .filter(|(window, _, away)| *away <= beside(*window))
            .min_by(|a, b| a.2.total_cmp(&b.2));
        other.map(|(with, stand, away)| (together(with, stand, at, floor), away))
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

    /// The ground under a village's windows if it stood on these squares, a circle for each square
    /// that has any.
    pub fn grounds(&self, number: u32, squares: &[Square], size: f32) -> Vec<Circle> {
        let on = |index: usize| {
            let places = self.windows().iter().map(|(_, a)| a).filter(move |a| a.village == number && a.square() == index);
            places.map(|a| Address { floor: 0, ..*a }).collect::<BTreeSet<_>>()
        };
        squares
            .iter()
            .enumerate()
            .filter_map(|(i, square)| Circle::round(&on(i).into_iter().map(|a| square.spot(a)).collect::<Vec<_>>(), size))
            .collect()
    }

    /// The ground under the small model of a village, held around `at`.
    pub fn model_grounds(&self, number: u32, at: [f32; 2], heading: f32, size: f32) -> Vec<Circle> {
        let mut circles = self.grounds(number, &self.turned(number, at, heading), size);
        if circles.is_empty() {
            circles.extend(Circle::round(&[at], size));
        }
        let small = |v: f32, about: f32| about + (v - about) * MODEL;
        circles.iter().map(|c| Circle { at: [small(c.at[0], at[0]), small(c.at[1], at[1])], radius: c.radius * MODEL }).collect()
    }

    /// Where a village would go with its windows around `at`. `was` is the last answer.
    pub fn put_down_village(&self, number: u32, at: [f32; 2], heading: f32, was: Option<&Ground<W>>, by: &Distances) -> Ground<W> {
        let squares = self.turned(number, at, heading);
        let held = self.model_grounds(number, at, heading, by.circle);
        let from = |stays: bool| if stays { by.split } else { by.merge };
        let village = self
            .villages()
            .iter()
            .filter(|v| v.number != number)
            .map(|v| (v.number, overlap(&held, &self.grounds(v.number, &v.squares, by.circle))))
            .filter(|(other, over)| *over >= from(matches!(was, Some(Ground::Village(n, _)) if n == other)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((other, _)) = village {
            return Ground::Village(other, at);
        }
        let window = self
            .alone()
            .iter()
            .filter_map(|(window, stand)| Some((*window, overlap(&held, &[Circle::round(&[stand.at], by.circle)?]))))
            .filter(|(window, over)| *over >= from(matches!(was, Some(Ground::Around(w, _)) if w == window)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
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

/// How much of a place's pull there is on a window `away` from it, with the next one `next` away: all
/// of it out past the last place, none half way between two.
pub fn pull(away: f32, next: f32) -> f32 {
    ((next - away) / (WIDTH / 2.0)).clamp(0.0, 1.0)
}

/// How far behind your hand, towards its place, a window stays.
pub fn stays_behind(away: f32, next: f32) -> f32 {
    (away - LOOSE).max(0.0) * STAYS * pull(away, next)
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
