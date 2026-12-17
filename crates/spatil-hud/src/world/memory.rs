//! The world's memory of where windows stood: undo, the timeline, places, and the input log a
//! replay plays back.

use std::collections::VecDeque;

/// Where a window rests: its home, its yaw in degrees, and whether it is minimized.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub home: [f32; 3],
    pub yaw: f32,
    pub minimized: bool,
}

/// The windows that stand somewhere other than where they started, by id.
pub type Arrangement = Vec<(u32, Place)>;

/// World undo: the place each moved window came from, newest last.
#[derive(Debug, Default)]
pub struct Undo {
    stack: Vec<(u32, Place)>,
}

impl Undo {
    /// How many moves are remembered; older ones are forgotten.
    pub const LIMIT: usize = 200;

    pub fn push(&mut self, window: u32, before: Place) {
        if self.stack.last() == Some(&(window, before)) {
            return;
        }
        self.stack.push((window, before));
        if self.stack.len() > Self::LIMIT {
            self.stack.remove(0);
        }
    }

    pub fn pop(&mut self) -> Option<(u32, Place)> {
        self.stack.pop()
    }

    pub fn len(&self) -> usize {
        self.stack.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }
}

/// The timeline: the arrangement each time the world came to rest, by time in ms.
#[derive(Debug, Default)]
pub struct Timeline {
    frames: Vec<(f64, Arrangement)>,
}

impl Timeline {
    pub const LIMIT: usize = 500;

    /// Keeps `arrangement` from time `t`, unless it is the one already kept last.
    pub fn record(&mut self, t: f64, arrangement: Arrangement) -> bool {
        if self.frames.last().is_some_and(|(_, last)| *last == arrangement) {
            return false;
        }
        self.frames.push((t, arrangement));
        if self.frames.len() > Self::LIMIT {
            self.frames.remove(0);
        }
        true
    }

    /// The arrangement the world rested in at time `t`; before the first frame, the first.
    pub fn at(&self, t: f64) -> Option<&Arrangement> {
        let i = self.frames.partition_point(|(ft, _)| *ft <= t);
        self.frames.get(i.saturating_sub(1)).map(|(_, a)| a)
    }

    /// The times of the first and last frames.
    pub fn span(&self) -> Option<(f64, f64)> {
        Some((self.frames.first()?.0, self.frames.last()?.0))
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

/// A place as text, for a link or the browser's storage: `id:x,y,z,yaw[,m];…`, to the millimetre.
pub fn encode(arrangement: &Arrangement) -> String {
    arrangement
        .iter()
        .map(|(id, p)| {
            let [x, y, z] = p.home.map(|v| (v * 1000.0).round() / 1000.0);
            let yaw = (p.yaw * 10.0).round() / 10.0;
            format!("{id}:{x},{y},{z},{yaw}{}", if p.minimized { ",m" } else { "" })
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The arrangement `encode` wrote, or nothing if any part of `text` isn't one.
pub fn decode(text: &str) -> Option<Arrangement> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    text.split(';')
        .map(|entry| {
            let (id, rest) = entry.split_once(':')?;
            let mut parts = rest.split(',');
            let mut num = || parts.next()?.trim().parse::<f32>().ok().filter(|v| v.is_finite());
            let (x, y, z, yaw) = (num()?, num()?, num()?, num()?);
            let minimized = match parts.next() {
                None => false,
                Some("m") => true,
                Some(_) => return None,
            };
            Some((id.trim().parse().ok()?, Place { home: [x, y, z], yaw, minimized }))
        })
        .collect()
}

/// What happened in the last `window_ms`, oldest first, for a replay.
#[derive(Debug)]
pub struct InputLog<T> {
    entries: VecDeque<(f64, T)>,
    window_ms: f64,
}

impl<T> InputLog<T> {
    pub fn new(window_ms: f64) -> Self {
        Self { entries: VecDeque::new(), window_ms }
    }

    pub fn push(&mut self, t: f64, input: T) {
        self.entries.push_back((t, input));
        while self.entries.front().is_some_and(|(ft, _)| *ft < t - self.window_ms) {
            self.entries.pop_front();
        }
    }

    /// Everything from time `t` on, oldest first.
    pub fn since(&self, t: f64) -> impl Iterator<Item = &(f64, T)> {
        self.entries.iter().filter(move |(ft, _)| *ft >= t)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
#[path = "../tests/world/memory.rs"]
mod tests;
