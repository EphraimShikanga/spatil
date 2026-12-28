//! The order windows are switched in, and one switch from its first step to its end.

use crate::body::Place;

/// Windows by recency (never-focused ones after, by id), then the minimized ones.
pub fn switch_order<T: Copy + PartialEq>(mru: &[T], windows: &[(T, u32, Option<u64>)]) -> Vec<T> {
    let mut sorted: Vec<&(T, u32, Option<u64>)> = windows.iter().collect();
    sorted.sort_by_key(|(w, id, _)| (mru.iter().position(|m| m == w).unwrap_or(usize::MAX), *id));
    let entries: Vec<(T, Option<u64>)> = sorted.into_iter().map(|(w, _, order)| (*w, *order)).collect();
    minimized_last(&entries)
}

/// Windows as given, then the minimized ones in the order they went.
pub fn minimized_last<T: Copy>(windows: &[(T, Option<u64>)]) -> Vec<T> {
    let mut minimized: Vec<(T, u64)> =
        windows.iter().filter_map(|(w, order)| order.map(|o| (*w, o))).collect();
    minimized.sort_by_key(|(_, order)| *order);
    windows
        .iter()
        .filter(|(_, order)| order.is_none())
        .map(|(w, _)| *w)
        .chain(minimized.into_iter().map(|(w, _)| w))
        .collect()
}

/// `order` with `group` first: what is on the glass is a glance away, the rest a turn.
pub fn group_first<T: Copy + PartialEq>(order: &[T], group: &[T]) -> Vec<T> {
    let (first, rest): (Vec<T>, Vec<T>) = order.iter().partition(|w| group.contains(w));
    first.into_iter().chain(rest).collect()
}

/// The modifiers that keep a switch open: those of the binding that started it, but Shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Held {
    /// Whether any of these is still down in `now`.
    pub fn still(&self, now: &Held) -> bool {
        (self.ctrl && now.ctrl) || (self.alt && now.alt) || (self.logo && now.logo)
    }
}

/// Who opened a switch, and so who may end it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Keys(Held),
    Gesture,
}

impl Owner {
    pub fn ends_on_keys(&self, now: &Held) -> bool {
        matches!(self, Owner::Keys(held) if !held.still(now))
    }

    pub fn ends_on_lift(&self) -> bool {
        *self == Owner::Gesture
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step<T> {
    pub left: Option<T>,
    pub entered: T,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ending<T> {
    Focus(T),
    Return(Place),
}

#[derive(Debug, Clone)]
pub struct Switch<T> {
    candidates: Vec<T>,
    index: Option<usize>,
    stepped: bool,
    start: Place,
    pub owner: Owner,
}

impl<T: Copy + PartialEq> Switch<T> {
    /// `None` when there is nothing to switch to but the focused window.
    pub fn begin(order: Vec<T>, focused: Option<T>, start: Place, owner: Owner) -> Option<Self> {
        if !order.iter().any(|w| Some(*w) != focused) {
            return None;
        }
        let index = focused.and_then(|f| order.iter().position(|w| *w == f));
        Some(Self { candidates: order, index, stepped: false, start, owner })
    }

    pub fn candidate(&self) -> Option<T> {
        self.stepped.then(|| self.index.map(|i| self.candidates[i])).flatten()
    }

    pub fn candidates(&self) -> &[T] {
        &self.candidates
    }

    /// The next live candidate either way, wrapping; `None` once every candidate is gone.
    pub fn step(&mut self, forward: bool, alive: impl Fn(T) -> bool) -> Option<Step<T>> {
        let n = self.candidates.len();
        let left = self.candidate();
        let mut index = self.index;
        for _ in 0..n {
            let next = match (index, forward) {
                (None, true) => 0,
                (None, false) => n - 1,
                (Some(i), true) => (i + 1) % n,
                (Some(i), false) => (i + n - 1) % n,
            };
            index = Some(next);
            if alive(self.candidates[next]) {
                self.index = index;
                self.stepped = true;
                return Some(Step { left, entered: self.candidates[next] });
            }
        }
        None
    }

    pub fn end(self, commit: bool, alive: impl Fn(T) -> bool) -> Ending<T> {
        match self.candidate() {
            Some(candidate) if commit && alive(candidate) => Ending::Focus(candidate),
            _ => Ending::Return(self.start),
        }
    }
}

#[cfg(test)]
#[path = "tests/switching.rs"]
mod tests;
