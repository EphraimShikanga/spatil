//! Focused windows: each in its tile on a monitor's glass, and the way there and back.

use cgmath::Vector3;
use hecs::Entity;
use smithay::desktop::layer_map_for_output;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::utils::{Logical, Point, Rectangle, Serial};
use smithay::wayland::shell::xdg::ToplevelSurface;
use spatil_config::OutputModel;
use spatil_world::body::Pose;
use spatil_world::glass::{Area, Side, floor_order};
use spatil_world::landing::Window;
use spatil_world::scenery::{Block, light_up};
use spatil_world::village::{Address, PLACES};

use crate::handlers::xdg_shell::answer;
use crate::input::resize::size_limits;
use crate::outputs::OutputSlot;
use crate::scene::WORLD_SCALE;
use crate::scene::animation::{AnimSnapshot, Tween};
use crate::scene::components::{Leaving, OnGlass, Opening, Presentation, SteppedOut, Transform, Unplaced, WaylandSurface};
use crate::redraw::Next;
use crate::state::SpatilState;

/// The strip of world round the tiles and between them.
pub(crate) const GAP: i32 = 8;
/// A window within this of its tile's size fills it: terminals keep to whole letters.
pub(crate) const NEARLY: i32 = 48;

const NO_WINDOWS: &str = "There are no windows on this floor";

const TILED: [State; 4] = [State::TiledLeft, State::TiledRight, State::TiledTop, State::TiledBottom];
/// Every state that says a window fills a space it is given.
pub(crate) const FILLING: [State; 5] = [State::Maximized, TILED[0], TILED[1], TILED[2], TILED[3]];

/// How near you the light on a side of the glass is, in units: nearer than anything you hold.
const LIT_AT: f32 = 0.25;

/// What an app is asked to be in a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fit {
    pub size: (i32, i32),
    pub grows: bool,
}

/// An app that can't be as large as its tile, or as small, keeps to what it can be. A limit of 0
/// is none.
pub(crate) fn fit(tile: (i32, i32), least: (i32, i32), most: (i32, i32)) -> Fit {
    let side = |tile: i32, least: i32, most: i32| if most > 0 { tile.min(most) } else { tile }.max(least).max(1);
    let size = (side(tile.0, least.0, most.0), side(tile.1, least.1, most.1));
    Fit { size, grows: size.0 >= tile.0 && size.1 >= tile.1 }
}

/// The nearest whole pixel, in logical units.
pub(crate) fn on_a_pixel(at: f64, per_unit: f64) -> f64 {
    (at * per_unit).round() / per_unit
}

/// Pixels of the screen to a logical unit, each way.
pub(crate) fn pixels_per_unit(slot: &OutputSlot) -> (f64, f64) {
    let (w, h) = slot.size();
    (slot.render_size.0.max(1) as f64 / w, slot.render_size.1.max(1) as f64 / h)
}

/// A window's size on this output's glass, in logical units: as many pixels as its app draws.
fn drawn_on(slot: &OutputSlot, size: (u32, u32)) -> (f64, f64) {
    let per = pixels_per_unit(slot);
    ((size.0 as f64 * slot.scale).round().max(1.0) / per.0, (size.1 as f64 * slot.scale).round().max(1.0) / per.1)
}

impl SpatilState {
    /// The output whose glass is meant at `location`. In mirror there is one.
    pub(crate) fn glass_at(&self, location: Point<f64, Logical>) -> String {
        let slot = match self.config.outputs.model_mode().0 {
            OutputModel::Mirror => None,
            _ => self.outputs.at(location),
        };
        slot.or(self.outputs.primary()).map(|s| s.name().to_string()).unwrap_or_default()
    }

    pub(crate) fn glass_here(&self) -> String {
        self.glass_at(self.pointer_location)
    }

    /// The part of an output its tiles fill: what panels leave free, less the gap round it, or the
    /// wider strip a small clock stands in.
    pub(crate) fn glass_area(&self, output: &str) -> Area {
        let area = self.free_area(output).inset(GAP);
        let orb = self.orb_slot().filter(|orb| orb.name() == output);
        let Some((slot, (strip, on_the_right))) = orb.zip(self.shell.clock_strip()) else { return area };
        let more = ((strip as f64 * slot.shell_scale(self.config.seeing.size) / slot.scale).round() as i32 - GAP).max(0);
        Area::new(if on_the_right { area.x } else { area.x + more }, area.y, area.w - more, area.h)
    }

    /// What panels leave free of an output.
    fn free_area(&self, output: &str) -> Area {
        let Some(slot) = self.outputs.by_name(output) else { return Area::default() };
        let mut free = layer_map_for_output(&slot.output).non_exclusive_zone();
        if free.size.w <= 0 || free.size.h <= 0 {
            free = Rectangle::from_size(slot.rect().size);
        }
        Area::new(free.loc.x, free.loc.y, free.size.w, free.size.h)
    }

    pub(crate) fn on_glass(&self, entity: Entity) -> bool {
        self.world.satisfies::<&OnGlass>(entity).unwrap_or(false)
    }

    /// Moves every window to where `glasses` has it now: onto the glass, to another tile, or back
    /// to its place.
    pub(crate) fn settle_glass(&mut self) {
        let mut tiles: Vec<(Entity, OnGlass)> = Vec::new();
        for slot in self.outputs.iter() {
            let output = slot.name().to_string();
            if let Some(glass) = self.glasses.get(&output) {
                let placed = glass.tiles(self.glass_area(&output), GAP);
                tiles.extend(placed.into_iter().map(|(window, tile)| (window, OnGlass { output: output.clone(), tile })));
            }
        }
        let was: Vec<(Entity, OnGlass)> = self.world.query::<&OnGlass>().iter().map(|(window, on)| (window, on.clone())).collect();
        for (window, _) in &was {
            if tiles.iter().any(|(there, _)| there == window) {
                continue;
            }
            let _ = self.world.remove_one::<OnGlass>(*window);
            if self.fullscreen_windows().iter().any(|(raised, _)| raised == window) {
                self.step_out(*window);
            }
            self.go_home(*window, self.config.animation.open_ms);
        }
        for (window, on) in tiles {
            if was.iter().any(|(there, before)| *there == window && *before == on) {
                continue;
            }
            let _ = self.world.remove_one::<Leaving>(window);
            let follows = self.follows_a_line(&on.output);
            let _ = self.world.insert_one(window, on);
            if !follows {
                self.fit_tile(window);
            }
        }
    }

    /// Tells the app its tile's size, and moves the window there.
    pub(crate) fn fit_tile(&mut self, entity: Entity) {
        let Ok(on) = self.world.get::<&OnGlass>(entity).map(|on| (*on).clone()) else { return };
        if self.is_fullscreen(entity) {
            return;
        }
        if let Some(toplevel) = self.toplevel_for(entity) {
            self.ask_to_fill(&toplevel, &on);
        }
        let pose = self.body_of(&on.output).place().pose;
        if let Some(end) = self.tile_pose(entity, &on, &pose) {
            self.pose_window(entity, end);
        }
    }

    /// Asks the app to fill a tile. None if it has been asked already.
    pub(crate) fn ask_to_fill(&self, toplevel: &ToplevelSurface, on: &OnGlass) -> Option<Serial> {
        self.fill(toplevel, on, self.glasses.shown(&on.output).len() < 2);
        toplevel.send_pending_configure()
    }

    /// The size and states for a tile, to go out with the next configure.
    pub(crate) fn fill(&self, toplevel: &ToplevelSurface, on: &OnGlass, alone: bool) {
        let (least, most) = size_limits(toplevel.wl_surface());
        let Fit { size, grows } = fit((on.tile.w, on.tile.h), least, most);
        toplevel.with_pending_state(|state| {
            state.size = Some(size.into());
            state.states.unset(State::Fullscreen);
            match alone && grows {
                true => state.states.set(State::Maximized),
                false => state.states.unset(State::Maximized),
            };
            for edge in TILED {
                match !alone && grows {
                    true => state.states.set(edge),
                    false => state.states.unset(edge),
                };
            }
        });
    }

    /// Where a window lies on the glass of someone at `pose`: its frame, not its shadow, in the
    /// middle of its tile, and its pixels on the screen's.
    fn tile_pose(&self, entity: Entity, on: &OnGlass, pose: &Pose) -> Option<AnimSnapshot> {
        let slot = self.outputs.by_name(&on.output)?;
        let tile = &on.tile;
        let buffer = self.world.get::<&WaylandSurface>(entity).ok()?.size;
        let (buffer, frame) = match self.toplevel_for(entity).filter(|_| buffer.0 > 0 && buffer.1 > 0) {
            Some(toplevel) => (buffer, self.window_geometry(toplevel.wl_surface(), buffer)),
            None => ((tile.w as u32, tile.h as u32), Rectangle::from_size((tile.w, tile.h).into())),
        };
        let (width, height) = drawn_on(slot, buffer);
        let per = pixels_per_unit(slot);
        let lean = self.leaning_in(on);
        let left = tile.x as f64 + (tile.w - frame.size.w) as f64 * lean.0 - frame.loc.x as f64;
        let top = tile.y as f64 + (tile.h - frame.size.h) as f64 * lean.1 - frame.loc.y as f64;
        let middle = (on_a_pixel(left, per.0) + width / 2.0, on_a_pixel(top, per.1) + height / 2.0);
        Some(AnimSnapshot {
            translation: self.through_the_glass(&on.output, middle, pose),
            rotation: pose.rotation(),
            scale: Vector3::new(width as f32 / WORLD_SCALE, height as f32 / WORLD_SCALE, 1.0),
            opacity: 1.0,
        })
    }

    /// The point someone at `pose` sees at `at` on an output, as far away as windows on the glass are.
    pub(crate) fn through_the_glass(&self, output: &str, at: (f64, f64), pose: &Pose) -> Vector3<f32> {
        let ((width, height), centre) = self.output_slice(output);
        let axes = pose.axes();
        let aside = axes.x * (at.0 - width / 2.0) as f32 - axes.y * (at.1 - height / 2.0) as f32;
        pose.position + pose.through(centre) * self.wgpu_state.working_distance() + aside / WORLD_SCALE
    }

    /// Lights up the side of the glass a window is about to be tiled on, before everything else.
    pub(crate) fn half_the_glass(&self, output: &str, side: Side) -> Vec<Block> {
        let area = self.glass_area(output);
        let half = (area.w - GAP) / 2;
        let left = if side == Side::Left { area.x } else { area.x + area.w - half };
        let middle = (left as f64 + half as f64 / 2.0, area.y as f64 + area.h as f64 / 2.0);
        let pose = *self.body_of(output).pose();
        let size = [half, area.h].map(|px| px as f32 / WORLD_SCALE);
        let window = Window { centre: self.through_the_glass(output, middle, &pose), rotation: pose.rotation(), size, pixel: 1.0 };
        let near = LIT_AT / self.wgpu_state.working_distance();
        light_up(&window).into_iter().map(|block| block.nearer(pose.position, near)).collect()
    }

    /// Puts a window beside what the glass had last, and you at it.
    pub(crate) fn tile_beside(&mut self, output: &str, window: Entity, side: Side) {
        let others: Vec<Entity> = self.glasses.get(output).map(|glass| glass.last()).unwrap_or_default().into_iter().filter(|w| *w != window).collect();
        self.glasses.add(output, window, side, self.last_used(&others));
        self.go_to_window(window);
    }

    /// A window's size in the world while it is on the glass, for a buffer of `size`.
    pub(crate) fn drawn_on_glass(&self, entity: Entity, size: (u32, u32)) -> Option<[f32; 2]> {
        let on = self.world.get::<&OnGlass>(entity).ok()?;
        let (width, height) = drawn_on(self.outputs.by_name(&on.output)?, size);
        Some([width as f32 / WORLD_SCALE, height as f32 / WORLD_SCALE])
    }

    /// Moves a window that shows; one that doesn't yet is simply there, so it opens in place.
    pub(crate) fn pose_window(&mut self, entity: Entity, end: AnimSnapshot) {
        if self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| s.visible) {
            return self.tween_to(entity, end);
        }
        let _ = self.world.remove_one::<Tween>(entity);
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            end.apply_to(transform);
        }
    }

    /// Where `entity` lies for someone at `pose`, fullscreen or in its tile.
    pub(crate) fn raised_pose(&self, entity: Entity, pose: &Pose) -> Option<AnimSnapshot> {
        if let Ok(presentation) = self.world.get::<&Presentation>(entity) {
            return self.presented_pose(entity, &presentation, pose);
        }
        let on = self.world.get::<&OnGlass>(entity).ok()?;
        self.tile_pose(entity, &on, pose)
    }

    /// Each window on `output` settles in the middle of its tile.
    pub(crate) fn settle_tiles(&mut self, output: &str) {
        for window in self.glasses.shown(output) {
            self.fit_tile(window);
        }
    }

    pub(crate) fn put_raised(&mut self, entity: Entity, pose: &Pose) {
        let Some(end) = self.raised_pose(entity, pose) else { return };
        if let Ok((transform, opening)) = self.world.query_one_mut::<(&mut Transform, &mut Opening)>(entity) {
            return AnimSnapshot::from(opening.0.at(&end.into())).apply_to(transform);
        }
        if let Ok((transform, tween)) = self.world.query_one_mut::<(&mut Transform, Option<&mut Tween>)>(entity) {
            match tween {
                Some(tween) => tween.follow(end.translation, end.rotation),
                None => (transform.translation, transform.rotation) = (end.translation, end.rotation),
            }
        }
    }

    /// Every window over the world, and the output it is on.
    fn raised(&self) -> Vec<(Entity, String)> {
        self.world
            .query::<(&WaylandSurface, Option<&Presentation>, Option<&OnGlass>)>()
            .iter()
            .filter(|(_, (surface, ..))| !surface.closing)
            .filter_map(|(entity, (_, presentation, on))| Some((entity, presentation.map(|p| &p.output).or(on.map(|on| &on.output))?.clone())))
            .collect()
    }

    /// Every frame: what is over the world is where it belongs on its output, however you moved
    /// and whatever size the app has drawn.
    pub(crate) fn carry_raised(&mut self) {
        for (entity, output) in self.raised() {
            let pose = *self.body_of(&output).pose();
            self.put_raised(entity, &pose);
        }
    }

    /// The outputs' layout, sizes or model changed under what is over the world.
    pub(crate) fn repose_raised(&mut self) {
        if self.config.outputs.model_mode().0 == OutputModel::Mirror {
            // There is one glass, the primary's.
            let one = self.glass_here();
            let others: Vec<String> = self.outputs.iter().map(|s| s.name().to_string()).filter(|name| *name != one).collect();
            for output in others {
                self.glasses.remove_monitor(&output);
            }
        }
        self.settle_glass();
        for (window, _) in self.fullscreen_windows() {
            self.size_presented(window);
        }
    }

    /// Once a frame: tiles follow the room they have, as a panel or the output changes it.
    pub(crate) fn tick_glass(&mut self) -> Next {
        let areas: Vec<(String, Area)> = self.outputs.iter().map(|s| (s.name().to_string(), self.glass_area(s.name()))).collect();
        let changed = areas != self.glass_areas;
        if changed {
            self.glass_areas = areas;
            self.settle_glass();
        }
        Next::moving(changed)
    }

    /// Whether the windows on `output`'s glass hide the world behind them.
    pub(crate) fn glass_covers(&self, output: &str) -> bool {
        let shown = self.glasses.shown(output);
        !shown.is_empty()
            && shown.iter().all(|window| {
                let Ok(on) = self.world.get::<&OnGlass>(*window) else { return false };
                let Some(toplevel) = self.toplevel_for(*window) else { return false };
                let still = !self.world.satisfies::<&Tween>(*window).unwrap_or(true) && !self.is_opening(*window);
                let size = self.world.get::<&WaylandSurface>(*window).map_or((0, 0), |s| s.size);
                let frame = self.window_geometry(toplevel.wl_surface(), size).size;
                still && frame.w + NEARLY >= on.tile.w && frame.h + NEARLY >= on.tile.h
            })
    }

    /// The same, and nothing shows through them either.
    pub(crate) fn glass_is_solid(&self, output: &str) -> bool {
        self.wgpu_state.windows_are_solid()
            && self.glass_covers(output)
            && self.glasses.shown(output).iter().all(|window| self.frame_of(*window).is_some_and(|frame| self.is_solid(*window, frame)))
    }

    /// Whether `location` is in the gap, on one of its lines, or on the panel of an app that is
    /// still opening: nothing there is the world's.
    pub(crate) fn in_the_gap(&self, location: Point<f64, Logical>) -> bool {
        let output = self.glass_at(location);
        if self.waits_on_glass(&output) {
            return true;
        }
        let Some(slot) = self.outputs.by_name(&output).filter(|_| !self.glasses.shown(&output).is_empty()) else { return false };
        let at = location - slot.position.to_f64();
        let area = self.glass_area(&output);
        let inside = |area: &Area| area.contains(at.x, at.y);
        let tiles = self.glasses.get(&output).map(|glass| glass.tiles(area, GAP)).unwrap_or_default();
        inside(&self.free_area(&output)) && !tiles.iter().any(|(_, tile)| inside(tile))
    }

    /// What is on the glass here goes back to its place, so you can see past it.
    pub(crate) fn clear_glass(&mut self, output: &str) -> bool {
        if self.glasses.step_back(output).is_empty() {
            return false;
        }
        self.settle_glass();
        true
    }

    pub(crate) fn clear_glass_here(&mut self) -> bool {
        self.clear_glass(&self.glass_here())
    }

    /// The window of these you used last.
    pub(crate) fn last_used(&self, of: &[Entity]) -> Option<Entity> {
        self.window_order().into_iter().find(|window| of.contains(window))
    }

    /// The keyboard goes to the window you used last on `output`'s glass, or to none.
    pub(crate) fn pass_keyboard_on(&mut self, output: &str) {
        match self.last_used(&self.glasses.shown(output)) {
            Some(window) => self.focus_entity(window),
            None => self.drop_focus(),
        }
    }

    /// `toggle_group`: what is on the glass goes back to its places and you step back; or what was
    /// there last comes forward, and you with it.
    pub(crate) fn toggle_group(&mut self) {
        if self.handling_a_window() || self.switching() {
            return;
        }
        self.learned_to_step_back();
        self.sync_active_view();
        let here = self.glass_here();
        let used = self.focused_entity();
        let shown = self.glasses.shown(&here);
        if self.clear_glass(&here) {
            if let Some(window) = used.filter(|w| shown.contains(w)).or(self.last_used(&shown)) {
                self.step_back_after(window, &here);
            }
            return;
        }
        let last = self.glasses.get(&here).map(|glass| glass.last()).unwrap_or_default();
        let at = self.wgpu_state.body.place().window.and_then(|id| self.entity_for_window_id(id));
        // The one you're at with the keyboard, even if it was never on the glass.
        let at = at.filter(|at| used == Some(*at) && self.villages.has(*at) && !last.contains(at));
        match at.or_else(|| self.last_used(&last)).or(used) {
            Some(window) => self.take_up(window),
            None => self.shell.show_hint("There is no window to bring forward"),
        }
    }

    /// `tile_floor`: every window on the floor you're at comes to the glass here, in the order they
    /// stand in.
    pub(crate) fn tile_floor(&mut self) {
        if self.busy_with_a_window() {
            return;
        }
        let here = self.glass_here();
        let used = self.focused_entity();
        let there = used.and_then(|window| self.villages.address_of(window));
        let Some(at) = there.or_else(|| self.address_at(&self.wgpu_state.body.place(), self.pointer_ahead())) else {
            // On its own, it is all there is on its floor.
            return match used.filter(|window| self.villages.has(*window)) {
                Some(window) => {
                    self.glasses.show_alone(&here, window);
                    self.go_to_window(window);
                }
                None => self.shell.show_hint(NO_WINDOWS),
            };
        };
        let floor: Vec<Entity> = (0..PLACES).filter_map(|place| self.villages.at(Address { place, ..at })).collect();
        let area = self.glass_area(&here);
        let order = floor_order(&floor, used, area.tall());
        let Some(first) = used.filter(|window| floor.contains(window)).or(self.last_used(&floor)) else {
            return self.shell.show_hint(NO_WINDOWS);
        };
        self.glasses.tile(&here, &order);
        self.settle_glass();
        self.land_on(first);
        self.focus_entity(first);
    }

    /// The app's own maximize button: it fills the glass alone, its group behind it.
    pub(crate) fn maximize_window(&mut self, entity: Entity) {
        let Some(toplevel) = self.toplevel_for(entity) else { return };
        // Not shown yet: `land_opened` decides, and what comes up to you fills the glass anyway.
        let opening = self.world.satisfies::<&Unplaced>(entity).unwrap_or(false);
        if opening || self.is_fullscreen(entity) || !self.villages.has(entity) || self.focused_entity() != Some(entity) {
            answer(&toplevel);
            return;
        }
        match self.world.get::<&OnGlass>(entity).ok().map(|on| on.output.clone()) {
            Some(output) if self.glasses.shown(&output).len() > 1 => {
                self.glasses.show_alone(&output, entity);
                self.settle_glass();
            }
            Some(_) => {
                answer(&toplevel);
            }
            None => {
                self.glasses.show_alone(&self.glass_here(), entity);
                self.go_to_window(entity);
            }
        }
    }

    /// The same button again: its group comes back, or it goes back to its place.
    pub(crate) fn unmaximize_window(&mut self, entity: Entity) {
        let Some(toplevel) = self.toplevel_for(entity) else { return };
        if self.is_fullscreen(entity) {
            answer(&toplevel);
            return;
        }
        if self.glasses.show_group(entity) {
            return self.settle_glass();
        }
        if let Some(output) = self.glasses.monitor_of(entity).map(str::to_string) {
            self.clear_glass(&output);
            self.step_back_after(entity, &output);
        }
        toplevel.with_pending_state(|state| {
            state.states.unset(State::Maximized);
        });
        answer(&toplevel);
    }

    /// One window goes back to its place, still running, and leaves its group. If it was the last,
    /// you step back from it, and it keeps the keyboard.
    pub(crate) fn send_back(&mut self, entity: Entity) {
        let entity = self.family_root(entity);
        let output = self.glasses.monitor_of(entity).map(str::to_string);
        let used = self.focused_entity() == Some(entity);
        if self.holding(entity) {
            self.cancel_drag();
        }
        self.drop_resize_of(entity);
        self.glasses.send_back(entity);
        self.settle_glass();
        let _ = self.world.remove_one::<SteppedOut>(entity);
        match output {
            Some(output) if used && self.glasses.shown(&output).is_empty() => self.step_back_after(entity, &output),
            output if used => self.pass_keyboard_on(&output.unwrap_or_default()),
            _ => {}
        }
    }

    /// A closing window leaves its tile to the others.
    pub(crate) fn leave_glass(&mut self, entity: Entity) {
        let output = self.glasses.monitor_of(entity).map(str::to_string);
        let used = self.focused_window().map(|e| self.family_root(e)) == Some(entity);
        self.glasses.forget(entity);
        let _ = self.world.remove_one::<OnGlass>(entity);
        let _ = self.world.remove_one::<Presentation>(entity);
        self.settle_glass();
        if let Some(output) = output.filter(|output| used && !self.glasses.shown(output).is_empty()) {
            self.pass_keyboard_on(&output);
        }
    }

    /// For `scene_state`: each output's glass.
    pub(crate) fn glass_report(&self) -> serde_json::Value {
        let ids = |windows: &[Entity]| -> Vec<u32> {
            windows.iter().filter_map(|w| self.world.get::<&WaylandSurface>(*w).ok().map(|s| s.window_id)).collect()
        };
        let rect = |a: &Area| [a.x, a.y, a.w, a.h];
        self.outputs
            .iter()
            .map(|slot| {
                let area = self.glass_area(slot.name());
                let glass = self.glasses.get(slot.name());
                let report = serde_json::json!({
                    "area": rect(&area),
                    "shown": glass.map(|g| ids(&g.shown())).unwrap_or_default(),
                    "last": glass.map(|g| ids(&g.last())).unwrap_or_default(),
                    "group": glass.map(|g| ids(g.group())).unwrap_or_default(),
                    "lines": glass.map(|g| g.lines(area, GAP).iter().map(|(_, line)| rect(line)).collect::<Vec<_>>()).unwrap_or_default(),
                });
                (slot.name().to_string(), report)
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    pub(crate) fn tile_report(&self, entity: Entity) -> serde_json::Value {
        match self.world.get::<&OnGlass>(entity) {
            Ok(on) => serde_json::json!({ "output": on.output, "tile": [on.tile.x, on.tile.y, on.tile.w, on.tile.h] }),
            Err(_) => serde_json::Value::Null,
        }
    }
}

#[cfg(test)]
#[path = "../tests/state/glass.rs"]
mod tests;
