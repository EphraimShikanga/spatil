//! Which place each window has: villages of buildings, with three floors of three places each.

use spatil_config::Direction;
use serde::{Deserialize, Serialize};

pub const FLOORS: u8 = 3;
pub const PLACES: u8 = 3;
/// Buildings round one square, a quarter turn from each other.
pub const SIDES: u32 = 4;
/// Between the middles of two squares, in radii: both can fill up without touching.
pub const APART: f32 = 2.3;
/// This near the middle of a village's square, in radii, you are in that village.
pub const REACH: f32 = 2.2;

/// The first window on a floor takes the middle, the next the right, then the left.
const FILL_ORDER: [u8; PLACES as usize] = [1, 2, 0];
/// Which building to try next: this one, then to its right, its left, and across the square.
const SIDE_ORDER: [u32; SIDES as usize] = [0, 1, 3, 2];

/// Villages and buildings count from 1; floors from the ground up and places from the left, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Address {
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
        (self.at[0] - at[0]).hypot(self.at[1] - at[1])
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Village {
    pub number: u32,
    /// Only once someone named it.
    pub name: Option<String>,
    pub squares: Vec<Square>,
}

impl Village {
    pub fn name(&self) -> String {
        self.name.clone().unwrap_or_else(|| format!("Village {}", self.number))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Destination {
    /// Whoever has it already swaps.
    Place(Address),
    /// A new village, as near `square` as the others leave room for.
    Land { square: Square, floor: u8, number: Option<u32> },
}

/// Every village, and which window has which place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Villages<W> {
    villages: Vec<Village>,
    windows: Vec<(W, Address)>,
    /// Village numbers, the one you were in last first.
    visited: Vec<u32>,
}

impl<W> Default for Villages<W> {
    fn default() -> Self {
        Self { villages: Vec::new(), windows: Vec::new(), visited: Vec::new() }
    }
}

impl<W: Copy + PartialEq> Villages<W> {
    pub fn villages(&self) -> &[Village] {
        &self.villages
    }

    pub fn windows(&self) -> &[(W, Address)] {
        &self.windows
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

    /// The village `at` is in, and the first building of the square it is nearest to.
    pub fn standing_in(&self, at: [f32; 2]) -> Option<(u32, u32)> {
        self.villages
            .iter()
            .flat_map(|v| v.squares.iter().enumerate().map(|(i, s)| (s.distance(at), v.number, i as u32 * SIDES + 1)))
            .filter(|(distance, ..)| *distance <= REACH)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, number, building)| (number, building))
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
        let here = near.square() as u32;
        let built = self.buildings(near.village);
        let round = |square: u32| {
            SIDE_ORDER.map(|turn| square * SIDES + (near.side() + turn) % SIDES + 1)
        };
        let elsewhere = (0..squares).filter(|square| *square != here);
        let (standing, empty): (Vec<u32>, Vec<u32>) = std::iter::once(here)
            .chain(elsewhere)
            .flat_map(round)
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

    /// Puts `window` there, new or not. `None` leaves everything as it was: no such place.
    pub fn settle(&mut self, window: W, to: Destination) -> Option<Address> {
        let to = match to {
            Destination::Place(to) => {
                if !self.exists(to) {
                    return None;
                }
                to
            }
            Destination::Land { square, floor, number } => {
                if floor >= FLOORS || number.is_some_and(|n| n == 0 || self.village(n).is_some()) {
                    return None;
                }
                self.close(window);
                let number = number.unwrap_or_else(|| self.free_number());
                let square = self.clear_of_others(square);
                self.villages.push(Village { number, name: None, squares: vec![square] });
                self.villages.sort_by_key(|v| v.number);
                Address { village: number, building: 1, floor, place: 1 }
            }
        };
        let from = self.address_of(window);
        if from == Some(to) {
            return from;
        }
        self.reach(to);
        if let Some(other) = self.at(to) {
            let out = from.unwrap_or_else(|| self.next_free(to, &[to.floor]));
            self.reach(out);
            self.set(other, out);
        }
        self.set(window, to);
        self.tidy();
        Some(to)
    }

    /// Nothing else moves. A village nobody named goes with its last window.
    pub fn close(&mut self, window: W) {
        self.windows.retain(|(w, _)| *w != window);
        self.tidy();
    }

    /// An empty name takes it away again. False if there is no such village.
    pub fn rename(&mut self, number: u32, name: &str) -> bool {
        let Some(village) = self.villages.iter_mut().find(|v| v.number == number) else {
            return false;
        };
        let name = name.trim();
        village.name = (!name.is_empty()).then(|| name.to_string());
        self.tidy();
        true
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

    /// The window you'd turn to: the nearest on this floor, then on any. Never more than half way
    /// round a square.
    pub fn neighbour(&self, from: Address, direction: Direction) -> Option<W> {
        match direction {
            Direction::Up => (from.floor + 1..FLOORS).find_map(|floor| self.nearest_on(Address { floor, ..from })),
            Direction::Down => (0..from.floor).rev().find_map(|floor| self.nearest_on(Address { floor, ..from })),
            Direction::Left | Direction::Right => {
                let columns = self.columns(from, direction);
                columns.iter().find_map(|a| self.at(*a)).or_else(|| {
                    columns.iter().find_map(|a| {
                        let mut floors: Vec<u8> = (0..FLOORS).filter(|f| *f != from.floor).collect();
                        floors.sort_by_key(|f| f.abs_diff(from.floor));
                        floors.into_iter().find_map(|floor| self.at(Address { floor, ..*a }))
                    })
                })
            }
        }
    }

    fn nearest_on(&self, wanted: Address) -> Option<W> {
        let mut places: Vec<u8> = (0..PLACES).collect();
        places.sort_by_key(|p| p.abs_diff(wanted.place));
        places.into_iter().find_map(|place| self.at(Address { place, ..wanted }))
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

    fn set(&mut self, window: W, to: Address) {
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
            let square = self.clear_of_others(first);
            if let Some(village) = self.villages.iter_mut().find(|v| v.number == to.village) {
                village.squares.push(square);
            }
        }
    }

    fn tidy(&mut self) {
        let windows = &self.windows;
        for village in &mut self.villages {
            let used = windows.iter().filter(|(_, a)| a.village == village.number).map(|(_, a)| a.square() + 1).max();
            village.squares.truncate(used.unwrap_or(1));
        }
        self.villages.retain(|v| v.name.is_some() || windows.iter().any(|(_, a)| a.village == v.number));
        let villages = &self.villages;
        self.visited.retain(|n| villages.iter().any(|v| v.number == *n));
    }

    fn free_number(&self) -> u32 {
        (1..).find(|n| self.village(*n).is_none()).unwrap_or(1)
    }

    /// The nearest spot to `wanted` that leaves every square there is its room.
    fn clear_of_others(&self, wanted: Square) -> Square {
        const RING: f32 = 0.1;
        const RINGS: u32 = 2000;
        const ANGLES: u32 = 48;
        let taken: Vec<Square> = self.villages.iter().flat_map(|v| v.squares.iter().copied()).collect();
        let clear = |at: [f32; 2]| taken.iter().all(|s| s.distance(at) >= APART);
        let spot = (0..RINGS).flat_map(|ring| (0..ANGLES).map(move |i| (ring as f32 * RING, i))).find_map(|(radius, i)| {
            let angle = wanted.heading + i as f32 * std::f32::consts::TAU / ANGLES as f32;
            let at = [wanted.at[0] - angle.sin() * radius, wanted.at[1] - angle.cos() * radius];
            clear(at).then_some(at)
        });
        Square { at: spot.unwrap_or(wanted.at), ..wanted }
    }
}

#[cfg(test)]
#[path = "tests/village.rs"]
mod tests;
