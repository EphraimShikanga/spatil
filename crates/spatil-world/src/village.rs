//! Where each window is: in a village of buildings, with three floors of three places each, or on its own.

use std::f32::consts::FRAC_PI_2;

use spatil_config::Direction;
use serde::{Deserialize, Serialize};

pub const FLOORS: u8 = 3;
pub const PLACES: u8 = 3;
/// Buildings round one square, a quarter turn from each other.
pub const SIDES: u32 = 4;
/// Between the middles of two squares, in radii: both can fill up without touching.
pub const APART: f32 = 2.3;
/// Between the middles of two windows on their own, in radii: more than the width of either.
pub const ROOM: f32 = 0.5;
/// From the middle of a square to a window on its own, in radii: outside the buildings all round.
pub const CLEAR: f32 = 1.3;
/// Between two neighbours on a floor.
pub const TURN: f32 = 25.0 * std::f32::consts::PI / 180.0;
/// This near the middle of a village's square, in radii, you are in that village.
pub const REACH: f32 = 2.2;

/// The first window on a floor takes the middle, the next the right, then the left.
const FILL_ORDER: [u8; PLACES as usize] = [1, 2, 0];
/// Which building to try next: this one, then to its right, its left, and across the square.
const SIDE_ORDER: [u32; SIDES as usize] = [0, 1, 3, 2];

/// Villages and buildings count from 1; floors from the ground up and places from the left, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Address {
    #[serde(rename = "workspace")]
    pub village: u32,
    pub building: u32,
    pub floor: u8,
    pub place: u8,
}

impl Address {
    /// Which of its village's squares it is on.
    pub fn square(&self) -> usize {
        (self.building.saturating_sub(1) / SIDES) as usize
    }

    /// Which side of that square its building stands on, clockwise.
    pub fn side(&self) -> u32 {
        self.building.saturating_sub(1) % SIDES
    }
}

/// Where a square's middle is on the land (x right, z towards you), in radii of the square, and
/// the way you look at its first building.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Square {
    pub at: [f32; 2],
    pub heading: f32,
}

impl Square {
    pub fn distance(&self, at: [f32; 2]) -> f32 {
        apart(self.at, at)
    }

    /// Which way you look at a place on it.
    pub fn heading_to(&self, address: Address) -> f32 {
        self.heading - address.side() as f32 * FRAC_PI_2 + (1.0 - address.place as f32) * TURN
    }

    /// Where a place on it is on the land.
    pub fn spot(&self, address: Address) -> [f32; 2] {
        ahead(self.at, self.heading_to(address), 1.0)
    }

    /// The one whose first building has its middle place at `at`, for someone who looks along `heading`.
    pub fn facing(at: [f32; 2], heading: f32) -> Self {
        Self { at: ahead(at, heading, -1.0), heading }
    }
}

/// Where a window on its own stands: the middle of its foot, in radii of a square, and the way you
/// look at it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stand {
    pub at: [f32; 2],
    pub heading: f32,
    pub floor: u8,
}

pub fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn ahead(at: [f32; 2], heading: f32, by: f32) -> [f32; 2] {
    [at[0] - heading.sin() * by, at[1] - heading.cos() * by]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Village {
    pub number: u32,
    /// None for the one its number gives it.
    pub name: Option<String>,
    /// Someone named it, so it stays when it is empty.
    pub named: bool,
    pub squares: Vec<Square>,
    /// It goes with its last window, named or not.
    #[serde(default)]
    pub leaving: bool,
}

impl Village {
    pub fn name(&self) -> String {
        self.name.clone().unwrap_or_else(|| format!("Workspace {}", self.number))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Destination<W> {
    /// Whoever has it already swaps.
    Place(Address),
    /// On its own, as near there as the others leave room for.
    Alone(Stand),
    /// Beside `with`, until now on its own, in a new village round `square`.
    Together { with: W, square: Square, floor: u8, place: u8 },
    /// In a new village with this number.
    Village { number: u32, square: Square, floor: u8 },
}

/// Every village, and where each window is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Villages<W> {
    villages: Vec<Village>,
    windows: Vec<(W, Address)>,
    alone: Vec<(W, Stand)>,
    /// Village numbers, the one you were in last first.
    visited: Vec<u32>,
}

impl<W> Default for Villages<W> {
    fn default() -> Self {
        Self { villages: Vec::new(), windows: Vec::new(), alone: Vec::new(), visited: Vec::new() }
    }
}

impl<W: Copy + PartialEq> Villages<W> {
    pub fn villages(&self) -> &[Village] {
        &self.villages
    }

    /// Those in a village.
    pub fn windows(&self) -> &[(W, Address)] {
        &self.windows
    }

    /// Those in none.
    pub fn alone(&self) -> &[(W, Stand)] {
        &self.alone
    }

    pub fn everyone(&self) -> Vec<W> {
        self.windows.iter().map(|(w, _)| *w).chain(self.alone.iter().map(|(w, _)| *w)).collect()
    }

    pub fn in_village(&self, number: u32) -> Vec<W> {
        self.windows.iter().filter(|(_, a)| a.village == number).map(|(w, _)| *w).collect()
    }

    pub fn village(&self, number: u32) -> Option<&Village> {
        self.villages.iter().find(|v| v.number == number)
    }

    pub fn square_of(&self, address: Address) -> Option<Square> {
        self.village(address.village)?.squares.get(address.square()).copied()
    }

    pub fn address_of(&self, window: W) -> Option<Address> {
        self.windows.iter().find(|(w, _)| *w == window).map(|(_, a)| *a)
    }

    pub fn stand_of(&self, window: W) -> Option<Stand> {
        self.alone.iter().find(|(w, _)| *w == window).map(|(_, s)| *s)
    }

    pub fn has(&self, window: W) -> bool {
        self.address_of(window).is_some() || self.stand_of(window).is_some()
    }

    pub fn at(&self, address: Address) -> Option<W> {
        self.windows.iter().find(|(_, a)| *a == address).map(|(w, _)| *w)
    }

    /// Its occupied buildings, in order.
    pub fn buildings(&self, village: u32) -> Vec<u32> {
        let mut buildings: Vec<u32> =
            self.windows.iter().filter(|(_, a)| a.village == village).map(|(_, a)| a.building).collect();
        buildings.sort_unstable();
        buildings.dedup();
        buildings
    }

    /// The village `at` is in.
    pub fn standing_in(&self, at: [f32; 2]) -> Option<u32> {
        self.villages
            .iter()
            .flat_map(|v| v.squares.iter().map(|s| (s.distance(at), v.number)))
            .filter(|(distance, _)| *distance <= REACH)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, number)| number)
    }

    /// Whether a window can go there: the village exists, and the building is on one of its
    /// squares or the next one it would get.
    pub fn exists(&self, to: Address) -> bool {
        to.building > 0
            && to.floor < FLOORS
            && to.place < PLACES
            && self.village(to.village).is_some_and(|v| to.square() <= v.squares.len())
    }

    /// Where the next new window goes, for someone at `near`, on the first of `floors` with room
    /// before a building next door.
    pub fn next_free(&self, near: Address, floors: &[u8]) -> Address {
        let squares = self.village(near.village).map_or(1, |v| v.squares.len()) as u32;
        let built = self.buildings(near.village);
        let (standing, empty): (Vec<u32>, Vec<u32>) = self
            .buildings_from(near)
            .take_while(|building| *building <= squares * SIDES)
            .partition(|building| *building == near.building || built.contains(building));
        standing
            .into_iter()
            .chain(empty)
            .chain([squares * SIDES + 1])
            .flat_map(|building| {
                floors.iter().flat_map(move |floor| {
                    FILL_ORDER.map(|place| Address { village: near.village, building, floor: *floor, place })
                })
            })
            .find(|address| self.at(*address).is_none())
            .unwrap_or(near)
    }

    /// Puts `window` there, new or not. False leaves everything as it was: no such place.
    pub fn settle(&mut self, window: W, to: Destination<W>) -> bool {
        match to {
            Destination::Place(to) => self.exists(to) && self.settle_at(window, to),
            Destination::Alone(stand) => {
                if stand.floor >= FLOORS {
                    return false;
                }
                self.close(window);
                let stand = self.clear_stand(stand);
                self.alone.push((window, stand));
                true
            }
            Destination::Together { with, square, floor, place } => {
                let Some(stand) = self.stand_of(with).filter(|_| with != window) else { return false };
                let own = Address { village: 0, building: 1, floor, place };
                let theirs = Address { floor: stand.floor, place: PLACES / 2, ..own };
                if floor >= FLOORS || place >= PLACES || own == theirs {
                    return false;
                }
                self.close(window);
                self.close(with);
                let village = self.found(self.free_number(), square);
                self.set(with, Address { village, ..theirs });
                self.set(window, Address { village, ..own });
                true
            }
            Destination::Village { number, square, floor } => {
                if floor >= FLOORS || number == 0 || self.village(number).is_some() {
                    return false;
                }
                self.close(window);
                let village = self.found(number, square);
                self.set(window, Address { village, building: 1, floor, place: PLACES / 2 });
                true
            }
        }
    }

    fn settle_at(&mut self, window: W, to: Address) -> bool {
        let from = self.address_of(window);
        if from == Some(to) {
            return true;
        }
        self.reach(to);
        if let Some(other) = self.at(to) {
            let out = from.unwrap_or_else(|| self.next_free(to, &[to.floor]));
            self.reach(out);
            self.set(other, out);
        }
        self.set(window, to);
        self.tidy();
        true
    }

    /// Nothing else moves. A village nobody named goes with its last window.
    pub fn close(&mut self, window: W) {
        self.windows.retain(|(w, _)| *w != window);
        self.alone.retain(|(w, _)| *w != window);
        self.tidy();
    }

    /// An empty name takes it away again. False if there is no such village.
    pub fn rename(&mut self, number: u32, name: &str) -> bool {
        let Some(village) = self.villages.iter_mut().find(|v| v.number == number) else {
            return false;
        };
        let name = name.trim();
        (village.name, village.named) = ((!name.is_empty()).then(|| name.to_string()), !name.is_empty());
        village.leaving = false;
        self.tidy();
        true
    }

    /// An empty one goes at once, another with its last window, unless a new one comes first.
    /// False if there is no such village.
    pub fn delete(&mut self, number: u32) -> bool {
        let Some(village) = self.villages.iter_mut().find(|v| v.number == number) else {
            return false;
        };
        village.leaving = true;
        self.tidy();
        true
    }

    /// Where its windows are: the middle of them, or of its first floor while it is empty.
    pub fn core(&self, number: u32) -> Option<[f32; 2]> {
        let spots: Vec<[f32; 2]> = self
            .windows
            .iter()
            .filter(|(_, a)| a.village == number)
            .filter_map(|(_, a)| Some(self.square_of(*a)?.spot(*a)))
            .collect();
        if spots.is_empty() {
            let first = Address { village: number, building: 1, floor: 0, place: PLACES / 2 };
            return self.square_of(first).map(|s| s.spot(first));
        }
        let sum = spots.iter().fold([0.0, 0.0], |[x, z], s| [x + s[0], z + s[1]]);
        Some(sum.map(|v| v / spots.len() as f32))
    }

    /// Its squares if its windows were around `at`, turned so that you look along `heading` at its
    /// first building with one.
    pub fn turned(&self, number: u32, at: [f32; 2], heading: f32) -> Vec<Square> {
        let Some(village) = self.village(number) else { return Vec::new() };
        let front = Address { village: number, building: self.buildings(number).first().copied().unwrap_or(1), floor: 0, place: 1 };
        let Some(looks) = self.square_of(front).map(|s| s.heading_to(front)) else { return Vec::new() };
        let turn = heading - looks;
        let middle = self.core(number).unwrap_or(at);
        let turned = |[x, z]: [f32; 2]| {
            let (x, z) = (x - middle[0], z - middle[1]);
            [at[0] + x * turn.cos() + z * turn.sin(), at[1] - x * turn.sin() + z * turn.cos()]
        };
        village.squares.iter().map(|s| Square { at: turned(s.at), heading: s.heading + turn }).collect()
    }

    /// Its squares with their middle at `at`, facing as they do.
    pub fn moved(&self, number: u32, at: [f32; 2]) -> Vec<Square> {
        let (Some(village), Some(middle)) = (self.village(number), self.middle(number)) else { return Vec::new() };
        let by = [at[0] - middle[0], at[1] - middle[1]];
        village.squares.iter().map(|s| Square { at: [s.at[0] + by[0], s.at[1] + by[1]], heading: s.heading }).collect()
    }

    /// The middle of all its squares.
    pub fn middle(&self, number: u32) -> Option<[f32; 2]> {
        let squares = &self.village(number)?.squares;
        let sum = squares.iter().fold([0.0, 0.0], |[x, z], s| [x + s.at[0], z + s.at[1]]);
        Some(sum.map(|v| v / squares.len() as f32))
    }

    /// Moves a village to these squares, one for each it has, or together to the nearest clear ground.
    pub fn move_village(&mut self, number: u32, squares: &[Square]) -> bool {
        if self.village(number).is_none_or(|v| v.squares.len() != squares.len()) {
            return false;
        }
        let clear = self.clear_ground(squares, Some(number));
        if let Some(village) = self.villages.iter_mut().find(|v| v.number == number) {
            village.squares = clear;
        }
        true
    }

    /// `other` becomes part of `stays`, whose windows don't move: in the free places of the building
    /// nearest to `near`, or each building whole, next door to it.
    pub fn join(&mut self, stays: u32, other: u32, near: [f32; 2]) -> bool {
        if stays == other {
            return false;
        }
        let (Some(first), Some(second)) = (self.village(stays), self.village(other)) else { return false };
        let (name, named) = (format!("{}_{}", first.name(), second.name()), first.named || second.named);
        let mut arriving: Vec<(W, Address)> = self.windows.iter().filter(|(_, a)| a.village == other).copied().collect();
        arriving.sort_by_key(|(_, a)| *a);
        self.windows.retain(|(_, a)| a.village != other);
        self.villages.retain(|v| v.number != other);
        if let Some(village) = self.villages.iter_mut().find(|v| v.number == stays) {
            (village.name, village.named, village.leaving) = (Some(name), named, false);
        }
        let nearest = self.nearest_building(stays, near);
        let places = self.rooms_in(stays, nearest, &arriving).unwrap_or_else(|| self.next_door(stays, nearest, &arriving));
        for ((window, _), to) in arriving.into_iter().zip(places) {
            self.reach(to);
            self.set(window, to);
        }
        self.tidy();
        true
    }

    fn nearest_building(&self, village: u32, near: [f32; 2]) -> u32 {
        let front = |building| Address { village, building, floor: 0, place: PLACES / 2 };
        let away = |building: &u32| self.square_of(front(*building)).map_or(f32::MAX, |s| apart(s.spot(front(*building)), near));
        self.buildings(village).into_iter().min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or(1)
    }

    /// A free place in `building` for each, on the floor it had and in the same order. None if
    /// they don't all fit.
    fn rooms_in(&self, village: u32, building: u32, arriving: &[(W, Address)]) -> Option<Vec<Address>> {
        let mut rooms = Vec::new();
        for floor in 0..FLOORS {
            let wanted = arriving.iter().filter(|(_, a)| a.floor == floor).count();
            let free = FILL_ORDER.map(|place| Address { village, building, floor, place }).into_iter().filter(|a| self.at(*a).is_none());
            let mut taken: Vec<Address> = free.take(wanted).collect();
            if taken.len() < wanted {
                return None;
            }
            taken.sort_unstable();
            rooms.push(taken.into_iter());
        }
        arriving.iter().map(|(_, a)| rooms[a.floor as usize].next()).collect()
    }

    /// The same places in the empty buildings nearest to `building`.
    fn next_door(&self, village: u32, building: u32, arriving: &[(W, Address)]) -> Vec<Address> {
        let near = Address { village, building, floor: 0, place: 0 };
        let built = self.buildings(village);
        let mut empty = self.buildings_from(near).filter(|b| !built.contains(b));
        let mut moved: Vec<(u32, u32)> = Vec::new();
        arriving
            .iter()
            .map(|(_, a)| {
                let known = moved.iter().find(|(from, _)| *from == a.building).map(|(_, to)| *to);
                let to = known.unwrap_or_else(|| {
                    let to = empty.next().unwrap_or(building);
                    moved.push((a.building, to));
                    to
                });
                Address { village, building: to, ..*a }
            })
            .collect()
    }

    /// Every building there could be, the nearest to `near`'s first, for ever on into new squares.
    fn buildings_from(&self, near: Address) -> impl Iterator<Item = u32> + use<W> {
        let squares = self.village(near.village).map_or(1, |v| v.squares.len()) as u32;
        let here = near.square() as u32;
        let round = move |square: u32| SIDE_ORDER.map(|turn| square * SIDES + (near.side() + turn) % SIDES + 1);
        std::iter::once(here).chain((0..squares).filter(move |s| *s != here)).flat_map(round).chain(squares * SIDES + 1..)
    }

    pub fn visit(&mut self, number: u32) {
        if self.visited.first() != Some(&number) && self.village(number).is_some() {
            self.visited.retain(|n| *n != number);
            self.visited.insert(0, number);
        }
    }

    /// The villages to choose from, starting with the last one you were in other than `here`,
    /// and `here` last.
    pub fn by_last_visit(&self, here: Option<u32>) -> Vec<u32> {
        let mut order = self.visited.clone();
        order.extend(self.villages.iter().map(|v| v.number).filter(|n| !self.visited.contains(n)));
        if let Some(here) = here
            && let Some(i) = order.iter().position(|n| *n == here)
        {
            order.remove(i);
            order.push(here);
        }
        order
    }

    /// The place one along, or one floor up or down. Past the end of a building comes the next.
    pub fn step(&self, from: Address, direction: Direction) -> Option<Address> {
        let squares = self.village(from.village)?.squares.len();
        let last = from.square() + 1 >= squares;
        match direction {
            Direction::Up => (from.floor + 1 < FLOORS).then(|| Address { floor: from.floor + 1, ..from }),
            Direction::Down => from.floor.checked_sub(1).map(|floor| Address { floor, ..from }),
            Direction::Right if from.place + 1 < PLACES => Some(Address { place: from.place + 1, ..from }),
            Direction::Left if from.place > 0 => Some(Address { place: from.place - 1, ..from }),
            Direction::Right => {
                let building = if from.side() + 1 < SIDES || !last { from.building + 1 } else { from.building + 1 - SIDES };
                Some(Address { building, place: 0, ..from })
            }
            Direction::Left => {
                let building = if from.building > 1 { from.building - 1 } else { SIDES };
                Some(Address { building, place: PLACES - 1, ..from })
            }
        }
    }

    /// The window you'd turn to, of those that `count`: the nearest on this floor, then on any.
    /// Never more than half way round a square.
    pub fn neighbour(&self, from: Address, direction: Direction, count: impl Fn(W) -> bool) -> Option<W> {
        let at = |address: Address| self.at(address).filter(|window| count(*window));
        let nearest_on = |floor: u8| {
            let mut places: Vec<u8> = (0..PLACES).collect();
            places.sort_by_key(|p| p.abs_diff(from.place));
            places.into_iter().find_map(|place| at(Address { floor, place, ..from }))
        };
        match direction {
            Direction::Up => (from.floor + 1..FLOORS).find_map(nearest_on),
            Direction::Down => (0..from.floor).rev().find_map(nearest_on),
            Direction::Left | Direction::Right => {
                let columns = self.columns(from, direction);
                columns.iter().find_map(|a| at(*a)).or_else(|| {
                    columns.iter().find_map(|a| {
                        let mut floors: Vec<u8> = (0..FLOORS).filter(|f| *f != from.floor).collect();
                        floors.sort_by_key(|f| f.abs_diff(from.floor));
                        floors.into_iter().find_map(|floor| at(Address { floor, ..*a }))
                    })
                })
            }
        }
    }

    fn columns(&self, from: Address, direction: Direction) -> Vec<Address> {
        let squares = self.village(from.village).map_or(0, |v| v.squares.len());
        let mut columns = Vec::new();
        let (mut at, mut turns) = (from, 0);
        for _ in 1..squares * (SIDES * PLACES as u32) as usize {
            let Some(next) = self.step(at, direction) else { break };
            if next.square() != at.square() {
                turns = 0;
            } else if next.building != at.building {
                turns += 1;
            }
            if turns > SIDES / 2 {
                break;
            }
            columns.push(next);
            at = next;
        }
        columns
    }

    /// Every place on the squares there are, taken or not.
    pub fn places(&self) -> impl Iterator<Item = Address> + '_ {
        self.villages.iter().flat_map(|v| {
            let number = v.number;
            (1..=v.squares.len() as u32 * SIDES).flat_map(move |building| {
                (0..FLOORS).flat_map(move |floor| {
                    (0..PLACES).map(move |place| Address { village: number, building, floor, place })
                })
            })
        })
    }

    fn found(&mut self, number: u32, square: Square) -> u32 {
        let squares = self.clear_ground(&[square], None);
        self.villages.push(Village { number, name: None, named: false, squares, leaving: false });
        self.villages.sort_by_key(|v| v.number);
        number
    }

    fn set(&mut self, window: W, to: Address) {
        self.alone.retain(|(w, _)| *w != window);
        if self.address_of(window).is_none_or(|a| a.village != to.village)
            && let Some(village) = self.villages.iter_mut().find(|v| v.number == to.village)
        {
            village.leaving = false;
        }
        match self.windows.iter_mut().find(|(w, _)| *w == window) {
            Some((_, address)) => *address = to,
            None => self.windows.push((window, to)),
        }
    }

    /// Gives the village the squares `to` needs.
    fn reach(&mut self, to: Address) {
        while let Some(village) = self.village(to.village)
            && village.squares.len() <= to.square()
            && let Some(first) = village.squares.first().copied()
        {
            let square = self.clear_ground(&[first], None);
            if let Some(village) = self.villages.iter_mut().find(|v| v.number == to.village) {
                village.squares.extend(square);
            }
        }
    }

    fn tidy(&mut self) {
        let windows = &self.windows;
        for village in &mut self.villages {
            let used = windows.iter().filter(|(_, a)| a.village == village.number).map(|(_, a)| a.square() + 1).max();
            village.squares.truncate(used.unwrap_or(1));
        }
        self.villages.retain(|v| (v.named && !v.leaving) || windows.iter().any(|(_, a)| a.village == v.number));
        let villages = &self.villages;
        self.visited.retain(|n| villages.iter().any(|v| v.number == *n));
    }

    fn free_number(&self) -> u32 {
        (1..).find(|n| self.village(*n).is_none()).unwrap_or(1)
    }

    /// These squares, moved together no further than leaves every other square and every window on
    /// its own its room. `own` is the village they belong to.
    fn clear_ground(&self, squares: &[Square], own: Option<u32>) -> Vec<Square> {
        let taken: Vec<Square> =
            self.villages.iter().filter(|v| Some(v.number) != own).flat_map(|v| v.squares.iter().copied()).collect();
        let moved = |by: [f32; 2]| squares.iter().map(move |s| Square { at: [s.at[0] + by[0], s.at[1] + by[1]], ..*s });
        let clear = |by: [f32; 2]| {
            moved(by).all(|s| {
                taken.iter().all(|t| t.distance(s.at) >= APART) && self.alone.iter().all(|(_, a)| s.distance(a.at) >= CLEAR)
            })
        };
        let by = nearest_clear(squares.first().map_or(0.0, |s| s.heading), clear);
        moved(by).collect()
    }

    fn clear_stand(&self, wanted: Stand) -> Stand {
        let moved = |by: [f32; 2]| [wanted.at[0] + by[0], wanted.at[1] + by[1]];
        let clear = |by: [f32; 2]| {
            let at = moved(by);
            self.villages.iter().flat_map(|v| &v.squares).all(|s| s.distance(at) >= CLEAR)
                && self.alone.iter().all(|(_, a)| apart(a.at, at) >= ROOM)
        };
        Stand { at: moved(nearest_clear(wanted.heading, clear)), ..wanted }
    }
}

/// The shortest way to somewhere `clear`, trying straight ahead along `heading` first.
fn nearest_clear(heading: f32, clear: impl Fn([f32; 2]) -> bool) -> [f32; 2] {
    const RING: f32 = 0.05;
    const RINGS: u32 = 4000;
    const ANGLES: u32 = 48;
    (0..RINGS)
        .flat_map(|ring| (0..if ring == 0 { 1 } else { ANGLES }).map(move |i| (ring as f32 * RING, i)))
        .map(|(radius, i)| ahead([0.0, 0.0], heading + i as f32 * std::f32::consts::TAU / ANGLES as f32, radius))
        .find(|by| clear(*by))
        .unwrap_or([0.0, 0.0])
}

#[cfg(test)]
#[path = "tests/village.rs"]
pub(crate) mod tests;
