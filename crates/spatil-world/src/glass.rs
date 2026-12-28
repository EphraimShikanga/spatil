//! The windows on each monitor's glass: up to four side by side, their tiles, and what comes back.

use std::collections::BTreeMap;

/// As many windows as a monitor's glass holds.
pub const MOST: usize = 4;
/// The large tile's share of the width, with three.
const LARGE: f32 = 0.58;
/// No line between two tiles comes nearer than this share to another, or to the edge.
const LEAST: f32 = 0.15;

/// A rectangle of a monitor, in its own pixels, y down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn tall(&self) -> bool {
        self.h > self.w
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x as f64 && y >= self.y as f64 && x < (self.x + self.w) as f64 && y < (self.y + self.h) as f64
    }

    pub fn inset(&self, by: i32) -> Self {
        Self { x: self.x + by, y: self.y + by, w: (self.w - 2 * by).max(1), h: (self.h - 2 * by).max(1) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A line between tiles that can be dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// Up and down, between what is left and right of it.
    Upright,
    /// Across, between what is above and below it; on a tall monitor there is one after each tile.
    Across(usize),
}

/// Where the lines between tiles are, as shares of the area.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cuts {
    upright: f32,
    across: f32,
    stacked: [f32; MOST - 1],
}

impl Cuts {
    fn even(count: usize) -> Self {
        Self {
            upright: if count == 3 { LARGE } else { 0.5 },
            across: 0.5,
            stacked: std::array::from_fn(|i| (i + 1) as f32 / count.max(1) as f32),
        }
    }
}

/// The two sides of a line at `share` of `length` from `start`: where the first ends and the
/// second begins, `gap` apart.
fn split(start: i32, length: i32, gap: i32, share: f32) -> (i32, i32) {
    let first = start + ((length - gap) as f32 * share).round() as i32;
    (first, first + gap)
}

fn lay_out(count: usize, area: Area, gap: i32, cuts: &Cuts) -> Vec<Area> {
    let Area { x, y, w, h } = area;
    let (right, bottom) = (x + w, y + h);
    if count <= 1 {
        return vec![area; count];
    }
    if area.tall() {
        let mut top = y;
        return (0..count)
            .map(|i| {
                let (end, next) = if i + 1 == count { (bottom, bottom) } else { split(y, h, gap, cuts.stacked[i]) };
                let tile = Area::new(x, top, w, end - top);
                top = next;
                tile
            })
            .collect();
    }
    let (left_end, right_start) = split(x, w, gap, cuts.upright);
    let (top_end, bottom_start) = split(y, h, gap, cuts.across);
    let (left_w, right_w) = (left_end - x, right - right_start);
    let (top_h, bottom_h) = (top_end - y, bottom - bottom_start);
    match count {
        2 => vec![Area::new(x, y, left_w, h), Area::new(right_start, y, right_w, h)],
        3 => vec![
            Area::new(x, y, left_w, h),
            Area::new(right_start, y, right_w, top_h),
            Area::new(right_start, bottom_start, right_w, bottom_h),
        ],
        _ => vec![
            Area::new(x, y, left_w, top_h),
            Area::new(right_start, y, right_w, top_h),
            Area::new(x, bottom_start, left_w, bottom_h),
            Area::new(right_start, bottom_start, right_w, bottom_h),
        ],
    }
}

/// One monitor's glass. A window shown alone leaves the group behind it as it was.
#[derive(Debug, Clone, PartialEq)]
pub struct Glass<W> {
    /// Two or more, in the order of their tiles.
    group: Vec<W>,
    cuts: Cuts,
    alone: Option<W>,
    out: bool,
}

impl<W> Default for Glass<W> {
    fn default() -> Self {
        Self { group: Vec::new(), cuts: Cuts::even(0), alone: None, out: false }
    }
}

impl<W: Copy + PartialEq> Glass<W> {
    /// What is on the glass now.
    pub fn shown(&self) -> Vec<W> {
        if self.out { self.last() } else { Vec::new() }
    }

    /// What was on the glass last, there now or not.
    pub fn last(&self) -> Vec<W> {
        self.alone.map_or_else(|| self.group.clone(), |w| vec![w])
    }

    pub fn group(&self) -> &[W] {
        &self.group
    }

    fn remembers(&self, window: W) -> bool {
        self.alone == Some(window) || self.group.contains(&window)
    }

    fn regroup(&mut self, group: Vec<W>) {
        if group.len() != self.group.len() {
            self.cuts = Cuts::even(group.len());
        }
        self.group = group;
        if self.group.len() == 1 {
            let last = self.group.remove(0);
            self.alone.get_or_insert(last);
        }
    }

    fn forget(&mut self, window: W) {
        if self.alone == Some(window) {
            self.alone = None;
        }
        if self.group.contains(&window) {
            self.regroup(self.group.iter().copied().filter(|w| *w != window).collect());
        }
        self.out &= !self.last().is_empty();
    }

    /// Each window on the glass and its tile.
    pub fn tiles(&self, area: Area, gap: i32) -> Vec<(W, Area)> {
        let shown = self.shown();
        let tiles = lay_out(shown.len(), area, gap, &self.cuts);
        shown.into_iter().zip(tiles).collect()
    }

    /// The lines between the tiles on the glass, and the room each has.
    pub fn lines(&self, area: Area, gap: i32) -> Vec<(Line, Area)> {
        let tiles: Vec<Area> = self.tiles(area, gap).into_iter().map(|(_, tile)| tile).collect();
        let upright = || (Line::Upright, Area::new(tiles[0].x + tiles[0].w, area.y, gap, area.h));
        let below = |tile: Area, line, x, w| (line, Area::new(x, tile.y + tile.h, w, gap));
        match tiles.len() {
            0 | 1 => Vec::new(),
            n if area.tall() => (0..n - 1).map(|i| below(tiles[i], Line::Across(i), area.x, area.w)).collect(),
            2 => vec![upright()],
            3 => vec![upright(), below(tiles[1], Line::Across(0), tiles[1].x, tiles[1].w)],
            _ => vec![upright(), below(tiles[0], Line::Across(0), area.x, area.w)],
        }
    }

    /// Puts `line` at `to`, in the area's pixels, as far as its neighbours let it.
    pub fn move_line(&mut self, line: Line, to: (f64, f64), area: Area, gap: i32) {
        let share = |to: f64, start: i32, length: i32| {
            ((to - start as f64 - gap as f64 / 2.0) / (length - gap).max(1) as f64) as f32
        };
        let (across, down) = (share(to.0, area.x, area.w), share(to.1, area.y, area.h));
        match line {
            Line::Upright => self.cuts.upright = across.clamp(LEAST, 1.0 - LEAST),
            Line::Across(i) if area.tall() => {
                let before = i.checked_sub(1).map_or(0.0, |i| self.cuts.stacked[i]);
                let after = if i + 2 < self.group.len() { self.cuts.stacked[i + 1] } else { 1.0 };
                self.cuts.stacked[i] = down.max(before + LEAST).min(after - LEAST);
            }
            Line::Across(_) => self.cuts.across = down.clamp(LEAST, 1.0 - LEAST),
        }
    }
}

/// Every monitor's glass, by the monitor's name. A window is on one of them at most.
#[derive(Debug, Clone, PartialEq)]
pub struct Glasses<W> {
    by_monitor: BTreeMap<String, Glass<W>>,
}

impl<W> Default for Glasses<W> {
    fn default() -> Self {
        Self { by_monitor: BTreeMap::new() }
    }
}

impl<W: Copy + PartialEq> Glasses<W> {
    pub fn get(&self, monitor: &str) -> Option<&Glass<W>> {
        self.by_monitor.get(monitor)
    }

    pub fn get_mut(&mut self, monitor: &str) -> Option<&mut Glass<W>> {
        self.by_monitor.get_mut(monitor)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Glass<W>)> {
        self.by_monitor.iter().map(|(monitor, glass)| (monitor.as_str(), glass))
    }

    pub fn shown(&self, monitor: &str) -> Vec<W> {
        self.get(monitor).map(Glass::shown).unwrap_or_default()
    }

    /// The monitor `window` is on the glass of.
    pub fn monitor_of(&self, window: W) -> Option<&str> {
        self.iter().find(|(_, glass)| glass.shown().contains(&window)).map(|(monitor, _)| monitor)
    }

    /// The monitor whose group `window` is in, on the glass or not.
    pub fn group_of(&self, window: W) -> Option<&str> {
        self.iter().find(|(_, glass)| glass.group.contains(&window)).map(|(monitor, _)| monitor)
    }

    fn take(&mut self, window: W, but: &str) {
        for (monitor, glass) in &mut self.by_monitor {
            if monitor != but && glass.remembers(window) {
                glass.forget(window);
            }
        }
    }

    /// `window` comes to the glass: with its whole group if it is in one, on that group's own
    /// monitor, else alone on `monitor`. Returns the monitor it is on.
    pub fn focus(&mut self, monitor: &str, window: W) -> String {
        if let Some(own) = self.monitor_of(window).or(self.group_of(window)).map(str::to_string) {
            let glass = self.by_monitor.entry(own.clone()).or_default();
            if !glass.shown().contains(&window) {
                glass.alone = None;
            }
            glass.out = true;
            return own;
        }
        self.show_alone(monitor, window);
        monitor.to_string()
    }

    /// `window` on its own, even if it is in the group: that stays behind it.
    pub fn show_alone(&mut self, monitor: &str, window: W) {
        self.take(window, monitor);
        let glass = self.by_monitor.entry(monitor.to_string()).or_default();
        glass.alone = Some(window);
        glass.out = true;
    }

    /// `window` on `monitor` and no other: with its group if that is here, else alone.
    pub fn show_on(&mut self, monitor: &str, window: W) {
        if self.shown(monitor).contains(&window) || self.group_of(window) == Some(monitor) {
            self.focus(monitor, window);
        } else {
            self.show_alone(monitor, window);
        }
    }

    /// The group comes back from behind `window`, if it is one of it.
    pub fn show_group(&mut self, window: W) -> bool {
        let Some(glass) = self.by_monitor.values_mut().find(|g| g.alone == Some(window) && g.group.contains(&window)) else {
            return false;
        };
        glass.alone = None;
        true
    }

    /// Puts `window` beside what `monitor` last had. When that is full it takes the tile of
    /// `typing_in`, which is returned.
    pub fn add(&mut self, monitor: &str, window: W, side: Side, typing_in: Option<W>) -> Option<W> {
        self.take(window, monitor);
        let glass = self.by_monitor.entry(monitor.to_string()).or_default();
        let mut group = match glass.alone {
            Some(alone) if alone != window && !glass.group.contains(&alone) => vec![alone],
            _ => glass.group.clone(),
        };
        group.retain(|w| *w != window);
        let mut replaced = None;
        if group.len() >= MOST {
            let at = typing_in.and_then(|t| group.iter().position(|w| *w == t)).unwrap_or(MOST - 1);
            replaced = Some(std::mem::replace(&mut group[at], window));
        } else {
            // With three, what is on the left stays there and the new one goes under it.
            let at = match side {
                Side::Right => group.len(),
                Side::Left if group.len() == 3 => 2,
                Side::Left => 0,
            };
            group.insert(at, window);
        }
        glass.alone = None;
        glass.regroup(group);
        glass.out = true;
        replaced
    }

    /// `windows` take the glass of `monitor`, in place of the group it had.
    pub fn tile(&mut self, monitor: &str, windows: &[W]) {
        match windows {
            [] => {}
            [window] => {
                self.focus(monitor, *window);
            }
            _ => {
                for window in windows {
                    self.take(*window, monitor);
                }
                let glass = self.by_monitor.entry(monitor.to_string()).or_default();
                glass.alone = None;
                glass.cuts = Cuts::even(windows.len().min(MOST));
                glass.group = windows.iter().copied().take(MOST).collect();
                glass.out = true;
            }
        }
    }

    /// Everything on `monitor`'s glass goes back to its place, to come back together.
    pub fn step_back(&mut self, monitor: &str) -> Vec<W> {
        let Some(glass) = self.by_monitor.get_mut(monitor) else { return Vec::new() };
        let shown = glass.shown();
        glass.out = false;
        shown
    }

    /// What stepped back comes to the glass again.
    pub fn come_back(&mut self, monitor: &str) -> Vec<W> {
        let Some(glass) = self.by_monitor.get_mut(monitor) else { return Vec::new() };
        glass.out = !glass.last().is_empty();
        glass.shown()
    }

    /// One window goes back to its place and leaves its group; what was behind it comes out. With
    /// nothing else to come back it is still the one that does.
    pub fn send_back(&mut self, window: W) {
        for glass in self.by_monitor.values_mut().filter(|g| g.remembers(window)) {
            if glass.group.is_empty() {
                glass.out = false;
            } else {
                glass.forget(window);
            }
        }
    }

    /// `window` is gone, or is no longer one to bring back.
    pub fn forget(&mut self, window: W) {
        self.by_monitor.values_mut().for_each(|glass| glass.forget(window));
    }

    /// `monitor` is gone: what was on its glass, which is on none now.
    pub fn remove_monitor(&mut self, monitor: &str) -> Vec<W> {
        self.by_monitor.remove(monitor).map(|glass| glass.shown()).unwrap_or_default()
    }
}

/// A floor's windows, left to right, in the order they are tiled: with three, the one you were at
/// gets the large tile.
pub fn floor_order<W: Copy + PartialEq>(windows: &[W], at: Option<W>, tall: bool) -> Vec<W> {
    let large = at.filter(|at| windows.len() == 3 && !tall && windows.contains(at));
    large.into_iter().chain(windows.iter().copied().filter(|w| Some(*w) != large)).collect()
}

#[cfg(test)]
#[path = "tests/glass.rs"]
mod tests;
