//! Dragging the line between two tiles, which gives one more room and the other less.

use hecs::Entity;
use smithay::input::pointer::CursorIcon;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Serial};
use spatil_world::glass::{Area, Line};

use crate::input::resize::{Edges, Pace, size_limits};
use crate::scene::components::OnGlass;
use crate::state::SpatilState;
use crate::state::glass::GAP;

pub(crate) struct LineDrag {
    output: String,
    line: Line,
    /// Where the line was, and where the pointer took hold of it.
    middle: (f64, f64),
    from: Point<f64, Logical>,
    paces: Vec<(Entity, Pace)>,
    /// Let go of; it is over once the apps have caught up.
    released: bool,
}

fn middle(line: &Area) -> (f64, f64) {
    (line.x as f64 + line.w as f64 / 2.0, line.y as f64 + line.h as f64 / 2.0)
}

/// The line along the side of `tile` that these edges name.
fn beside(tile: &Area, edges: Edges, lines: &[(Line, Area)]) -> Option<(Line, Area)> {
    let along = |line: &Area| match () {
        _ if line.h > line.w => edges.right && line.x == tile.x + tile.w || edges.left && line.x + line.w == tile.x,
        _ => edges.bottom && line.y == tile.y + tile.h || edges.top && line.y + line.h == tile.y,
    };
    lines.iter().find(|(_, line)| along(line)).copied()
}

/// Where a window sits in the room its tile has left while a line moves, 0 to 1 each way: against
/// the side away from it, so that side stays still.
fn leaning(tile: &Area, line: Line, at: (f64, f64)) -> (f64, f64) {
    let away = |start: i32, at: f64| if (start as f64) < at { 0.0 } else { 1.0 };
    match line {
        Line::Upright => (away(tile.x, at.0), 0.5),
        Line::Across(_) => (0.5, away(tile.y, at.1)),
    }
}

impl SpatilState {
    fn lines_on(&self, output: &str) -> Vec<(Line, Area)> {
        self.glasses.get(output).map(|glass| glass.lines(self.glass_area(output), GAP)).unwrap_or_default()
    }

    /// The line between two tiles at `location`.
    fn line_at(&self, location: Point<f64, Logical>) -> Option<(String, Line, Area)> {
        let output = self.glass_at(location);
        let at = location - self.outputs.by_name(&output)?.position.to_f64();
        let (line, area) = self.lines_on(&output).into_iter().find(|(_, area)| area.contains(at.x, at.y))?;
        Some((output, line, area))
    }

    pub(crate) fn pick_up_line(&mut self, location: Point<f64, Logical>) -> bool {
        let Some((output, line, area)) = self.line_at(location) else { return false };
        self.hold_line(output, line, &area, location);
        true
    }

    /// An app's own resize handle, in a tile: it moves the line on that side, if there is one.
    pub(crate) fn begin_client_line(&mut self, entity: Entity, edges: Edges, location: Point<f64, Logical>) -> bool {
        let Ok(on) = self.world.get::<&OnGlass>(entity).map(|on| (*on).clone()) else { return false };
        let Some((line, area)) = beside(&on.tile, edges, &self.lines_on(&on.output)) else { return false };
        self.hold_line(on.output, line, &area, location);
        true
    }

    fn hold_line(&mut self, output: String, line: Line, area: &Area, from: Point<f64, Logical>) {
        let paces = self.glasses.shown(&output).into_iter().map(|window| (window, Pace::default())).collect();
        self.line_drag = Some(LineDrag { output, line, middle: middle(area), from, paces, released: false });
    }

    pub(crate) fn holding_a_line(&self) -> bool {
        self.line_drag.as_ref().is_some_and(|d| !d.released)
    }

    pub(crate) fn update_line(&mut self, cursor: Point<f64, Logical>) -> bool {
        let Some(drag) = self.line_drag.as_ref().filter(|d| !d.released) else { return false };
        let by = cursor - drag.from;
        self.put_line((drag.middle.0 + by.x, drag.middle.1 + by.y));
        true
    }

    fn put_line(&mut self, to: (f64, f64)) {
        let Some(drag) = &self.line_drag else { return };
        let (output, line) = (drag.output.clone(), drag.line);
        let (area, to) = (self.glass_area(&output), self.with_room(&output, line, to));
        if let Some(glass) = self.glasses.get_mut(&output) {
            glass.move_line(line, to, area, GAP);
        }
        self.settle_glass();
    }

    /// As near to `to` as leaves the windows on both sides the least size they can be.
    fn with_room(&self, output: &str, line: Line, to: (f64, f64)) -> (f64, f64) {
        let Some((_, now)) = self.lines_on(output).into_iter().find(|(l, _)| *l == line) else { return to };
        let half = GAP as f64 / 2.0;
        let (mut x, mut y) = to;
        for (window, tile) in self.glasses.get(output).map(|glass| glass.tiles(self.glass_area(output), GAP)).unwrap_or_default() {
            let Some(toplevel) = self.toplevel_for(window) else { continue };
            let (least, _) = size_limits(toplevel.wl_surface());
            match line {
                Line::Upright if tile.x + tile.w == now.x => x = x.max((tile.x + least.0) as f64 + half),
                Line::Upright if tile.x == now.x + now.w => x = x.min((tile.x + tile.w - least.0) as f64 - half),
                Line::Across(_) if tile.y + tile.h == now.y => y = y.max((tile.y + least.1) as f64 + half),
                Line::Across(_) if tile.y == now.y + now.h => y = y.min((tile.y + tile.h - least.1) as f64 - half),
                _ => {}
            }
        }
        (x, y)
    }

    /// The windows on `output` follow a line you move: each at once, its app as fast as it can draw.
    pub(crate) fn follows_a_line(&self, output: &str) -> bool {
        self.line_drag.as_ref().is_some_and(|d| d.output == output)
    }

    /// How a window sits in its tile, 0 to 1 each way: in the middle, but while a line moves.
    pub(crate) fn leaning_in(&self, on: &OnGlass) -> (f64, f64) {
        let Some(drag) = self.line_drag.as_ref().filter(|d| d.output == on.output) else { return (0.5, 0.5) };
        let now = self.lines_on(&on.output).into_iter().find(|(line, _)| *line == drag.line);
        now.map_or((0.5, 0.5), |(line, area)| leaning(&on.tile, line, middle(&area)))
    }

    /// Once a frame: at most one configure to each app, and none while it hasn't answered the last.
    pub(crate) fn flush_line(&mut self) {
        let Some(mut drag) = self.line_drag.take() else { return };
        drag.paces.retain(|(window, _)| self.world.get::<&OnGlass>(*window).is_ok_and(|on| on.output == drag.output));
        for (window, pace) in &mut drag.paces {
            let Some((toplevel, on)) = self.toplevel_for(*window).zip(self.world.get::<&OnGlass>(*window).ok()) else { continue };
            if drag.released || !pace.ready((on.tile.w, on.tile.h)) {
                continue;
            }
            self.fill(&toplevel, &on, false);
            toplevel.with_pending_state(|state| state.states.set(State::Resizing));
            pace.sent(toplevel.send_pending_configure());
        }
        let caught_up = drag.released && drag.paces.iter().all(|(_, pace)| !pace.waits());
        if caught_up || drag.paces.len() < 2 {
            return self.settle_tiles(&drag.output);
        }
        self.line_drag = Some(drag);
    }

    pub(crate) fn line_acked(&mut self, surface: &WlSurface, serial: Serial) {
        let Some(window) = self.entity_for_surface(&surface.id()) else { return };
        if let Some((_, pace)) = self.line_drag.as_mut().and_then(|d| d.paces.iter_mut().find(|(w, _)| *w == window)) {
            pace.acked(serial);
        }
    }

    pub(crate) fn end_line(&mut self) -> bool {
        if !self.holding_a_line() {
            return false;
        }
        let Some(mut drag) = self.line_drag.take() else { return false };
        for (window, pace) in &mut drag.paces {
            let Some((toplevel, on)) = self.toplevel_for(*window).zip(self.world.get::<&OnGlass>(*window).ok()) else { continue };
            self.fill(&toplevel, &on, false);
            toplevel.with_pending_state(|state| state.states.unset(State::Resizing));
            pace.sent(toplevel.send_pending_configure());
        }
        drag.released = true;
        self.line_drag = Some(drag);
        true
    }

    /// Escape: it goes back to where you took hold of it.
    pub(crate) fn put_line_back(&mut self) {
        if let Some(start) = self.line_drag.as_ref().filter(|d| !d.released).map(|d| d.middle) {
            self.put_line(start);
            self.end_line();
        }
    }

    /// What the pointer shows over a line, or while it moves one.
    pub(crate) fn line_cursor(&self) -> Option<CursorIcon> {
        let held = self.line_drag.as_ref().filter(|d| !d.released).map(|d| d.line);
        let line = held.or_else(|| self.line_at(self.pointer_location).map(|(_, line, _)| line).filter(|_| !self.handling_a_window()))?;
        Some(if line == Line::Upright { CursorIcon::EwResize } else { CursorIcon::NsResize })
    }
}

#[cfg(test)]
#[path = "../tests/input/tile_line.rs"]
mod tests;
