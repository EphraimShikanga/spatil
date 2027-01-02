//! Getting in front of things: the one way a window is landed on, whoever asks, and where new ones open.

use cgmath::Vector3;
use hecs::Entity;
use smithay::utils::{Logical, Point};
use spatil_world::body::{Body, Place, Travel, Walk};
use spatil_world::landing::{self, Landing, Screen, Window};

use crate::outputs::{model_lens, symmetric_lens};
use crate::scene::WORLD_SCALE;
use crate::scene::animation::AnimSnapshot;
use crate::scene::components::{
    Asked, PickedBy, Presentation, Spotlight, Transform, Unplaced, WaylandSurface,
};
use crate::state::SpatilState;

/// How long a step by key or by wheel notch takes at walking speed, in seconds.
const STEP_S: f32 = 0.15;

impl SpatilState {
    pub(crate) fn travel(&self) -> Travel {
        if self.config.reduced_motion() { Travel::Fade } else { Travel::Fly }
    }

    /// Every output as the body sees through it, in slot order.
    pub(crate) fn screens(&self) -> Vec<Screen> {
        let model = self.config.outputs.model_mode().0;
        let fovy = self.wgpu_state.eye.fovy;
        let primary = self.outputs.primary().map(|p| p.rect());
        self.outputs
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let rect = slot.rect();
                let (w, h) = (rect.size.w.max(1) as f32, rect.size.h.max(1) as f32);
                let lens = model_lens(model, fovy, primary.unwrap_or(rect), rect, i == 0);
                Screen::new(lens.unwrap_or_else(|| symmetric_lens(fovy, w / h)), h)
            })
            .collect()
    }

    /// The middle of the pointer's output, on the plane one unit ahead: what "forward" means.
    pub(crate) fn pointer_ahead(&self) -> [f32; 2] {
        self.ahead_at(self.pointer_location)
    }

    pub(crate) fn ahead_at(&self, location: Point<f64, Logical>) -> [f32; 2] {
        self.outputs.at(location).map_or([0.0, 0.0], |s| self.output_slice(s.name()).1)
    }

    /// The point under `location`, on the plane one unit ahead of you.
    pub(crate) fn ahead_of(&self, location: Point<f64, Logical>) -> [f32; 2] {
        let Some(index) = self.outputs.index_at(location) else { return [0.0; 2] };
        let (screens, Some(rect)) = (self.screens(), self.outputs.get(index).map(|s| s.rect().to_f64())) else {
            return [0.0; 2];
        };
        let screen = &screens[index];
        let across = ((location.x - rect.loc.x) / rect.size.w.max(1.0)) as f32 * 2.0 - 1.0;
        let up = 1.0 - ((location.y - rect.loc.y) / rect.size.h.max(1.0)) as f32 * 2.0;
        [screen.centre[0] + screen.half[0] * across, screen.centre[1] + screen.half[1] * up]
    }

    /// Where `entity` stands, as something to land on.
    pub(crate) fn landing_window(&self, entity: Entity) -> Option<Window> {
        let spotlit = self.world.get::<&Presentation>(entity).ok().map(|p| p.ambient);
        let AnimSnapshot { translation, rotation, scale, .. } = self.home(entity).or(spotlit).or_else(|| self.resting(entity))?;
        let width = self.world.get::<&WaylandSurface>(entity).ok()?.size.0;
        let pixel = if width == 0 { 1.0 / WORLD_SCALE } else { scale.x / width as f32 };
        Some(Window { centre: translation, rotation, size: [scale.x, scale.y], pixel })
    }

    /// Another output than the one you'd land on that shows `entity` whole from where you stand,
    /// with nothing on its glass.
    pub(crate) fn shown_whole_on(&self, entity: Entity) -> Option<usize> {
        let window = self.landing_window(entity)?;
        let here = self.wgpu_state.body.place();
        let at_another = here.window.is_some_and(|id| self.entity_for_window_id(id) != Some(entity));
        if !at_another || self.independent() {
            return None;
        }
        let clear = |i: usize| self.outputs.get(i).is_some_and(|s| self.glasses.shown(s.name()).is_empty());
        self.screens().iter().enumerate().position(|(i, screen)| clear(i) && window.fills_its_part(&here.pose, screen))
    }

    /// Where landing on `entity` puts you, to see it on output `on`: where you are if another
    /// output already shows it whole.
    fn landing_before(&self, entity: Entity, on: usize) -> Option<(Landing, Window)> {
        let window = self.landing_window(entity)?;
        if self.shown_whole_on(entity) == Some(on) {
            return Some((Landing { pose: self.wgpu_state.body.place().pose, screen: on }, window));
        }
        let screens = self.screens();
        let landing = screens.get(on).is_some().then(|| landing::land(&window, &screens, on, self.wgpu_state.family()))?;
        Some((landing, window))
    }

    /// The place in front of a window that has one, on the output you last landed on.
    pub(crate) fn place_before(&self, entity: Entity) -> Option<Place> {
        let screens = self.screens();
        let on = self.landed_on.as_deref().and_then(|name| self.outputs.index_of(name)).unwrap_or(0);
        let home = self.back_from(entity, self.resting(entity)?);
        let (width, id) = self.world.get::<&WaylandSurface>(entity).ok().map(|s| (s.size.0, s.window_id))?;
        let window = Window {
            centre: home.translation,
            rotation: home.rotation,
            size: [home.scale.x, home.scale.y],
            pixel: home.scale.x / width.max(1) as f32,
        };
        let screens = screens.get(on).is_some().then_some(screens)?;
        Some(Place { pose: landing::land(&window, &screens, on, self.wgpu_state.family()).pose, window: Some(id) })
    }

    /// The output a window not on the glass yet comes to: the pointer's, or one that shows it whole.
    pub(crate) fn coming_to(&self, entity: Entity) -> usize {
        let pointer = self.outputs.index_of(&self.glass_here()).unwrap_or(0);
        self.shown_whole_on(entity).unwrap_or(pointer)
    }

    /// Travels to the front of `entity`, on the pointer's output where that can be.
    pub(crate) fn land_on(&mut self, entity: Entity) {
        let entity = self.family_root(entity);
        self.sync_active_view();
        self.land_on_output(entity, self.coming_to(entity), self.travel());
    }

    fn land_on_output(&mut self, entity: Entity, on: usize, travel: Travel) {
        if let Some((landing, window)) = self.landing_before(entity, on) {
            self.go_and_land(entity, landing, &window, travel);
        }
    }

    /// Turns until the focused window is on the monitor after the one it is on.
    pub(crate) fn turn_to_next_monitor(&mut self) {
        let Some(entity) = self.focused_entity().map(|e| self.family_root(e)) else { return };
        let screens = self.screens();
        if screens.len() < 2 || self.busy_with_a_window() {
            return;
        }
        if let Some(at) = self.glasses.monitor_of(entity).and_then(|name| self.outputs.index_of(name)) {
            return self.move_to_glass(entity, (at + 1) % screens.len());
        }
        let id = self.world.get::<&WaylandSurface>(entity).ok().map(|s| s.window_id);
        let at_it = self.wgpu_state.body.place().window == id;
        let landed = self.landed_on.as_deref().filter(|_| at_it).and_then(|name| self.outputs.index_of(name));
        let on = landed.or_else(|| self.outputs.index_at(self.pointer_location)).unwrap_or(0);
        let Some(window) = self.landing_window(entity) else { return };
        let landing = landing::land(&window, &screens, (on + 1) % screens.len(), self.wgpu_state.family());
        if landing.screen == on {
            return self.shell.show_hint("This window stands too low for the next monitor");
        }
        self.go_and_land(entity, landing, &window, self.travel());
    }

    /// Takes a focused window to another output's glass, out of its group.
    fn move_to_glass(&mut self, entity: Entity, on: usize) {
        let Some(output) = self.outputs.get(on).map(|s| s.name().to_string()) else { return };
        if self.config.outputs.model_mode().0 == spatil_config::OutputModel::Mirror {
            return;
        }
        self.glasses.show_alone(&output, entity);
        self.settle_glass();
        self.land_on_output(entity, on, self.travel());
    }

    pub(crate) fn go_and_land(&mut self, entity: Entity, landing: Landing, window: &Window, travel: Travel) {
        let Ok(id) = self.world.get::<&WaylandSurface>(entity).map(|s| s.window_id) else {
            return;
        };
        self.landed_on = self.outputs.get(landing.screen).map(|s| s.name().to_string());
        if let Some(body) = self.body_on(landing.screen) {
            body.land(landing.pose, window, id, travel);
        }
    }

    /// Gives a window not shown yet its place, now that it has a size: the next free one where
    /// you are, on the floor the pointer's output shows, or in front of you in the open.
    pub(crate) fn place_opening(&mut self, entity: Entity) {
        if !self.world.satisfies::<&Unplaced>(entity).unwrap_or(false)
            || self.is_dialog(entity)
            || self.villages.has(entity)
        {
            return;
        }
        let Ok((w, h)) = self.world.get::<&WaylandSurface>(entity).map(|s| s.size) else {
            return;
        };
        let screens = self.screens();
        let on = self.outputs.index_at(self.pointer_location).unwrap_or(0);
        let (Some(screen), Some(slot)) = (screens.get(on), self.outputs.get(on)) else {
            return;
        };
        let place = self.body_of(slot.name()).place();
        // An app's settings come to you rather than taking a place in the world.
        if self.world.satisfies::<&Spotlight>(entity).unwrap_or(false) {
            let size = [w as f32 / WORLD_SCALE, h as f32 / WORLD_SCALE];
            let window = landing::ahead_of(&place.pose, size, 1.0 / WORLD_SCALE, screen, self.wgpu_state.family());
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
                (transform.translation, transform.rotation) = (window.centre, window.rotation);
            }
            return;
        }
        let floors = self.layout().floors_shown(&screens, on, place.pose.position.y);
        let ahead = screen.centre;
        if !self.take_kept_place(entity) {
            let to = self.opening_beside_kept(entity, &place, ahead, &floors);
            self.settle_at(entity, to);
        }
        self.go_home(entity, 0.0);
    }

    /// A new window shows: it comes to you, unless you're in the middle of something.
    pub(crate) fn land_opened(&mut self, entity: Entity) {
        self.place_opening(entity);
        if self.world.remove_one::<Unplaced>(entity).is_err()
            || self.world.satisfies::<&Spotlight>(entity).unwrap_or(false)
        {
            return;
        }
        let picked = self.picked_shows(entity);
        let fullscreen = self.fullscreen_here();
        if self.is_dialog(entity) {
            let of = Some(self.family_root(entity));
            if fullscreen == of || self.focused_entity() == of {
                self.focus_entity(entity);
            }
            return;
        }
        // It asked to be fullscreen before it had a place; leaving that takes it to its tile.
        let output = self.world.get::<&Presentation>(entity).ok().map(|p| p.output.clone());
        if let Some(output) = output {
            let waited = self.take_over_panel(entity);
            let covered = self.hold_for(entity, &output) || waited.is_some();
            self.glasses.show_on(&output, entity);
            self.settle_glass();
            return match waited.filter(|(there, _)| *there == output) {
                Some((_, growth)) => self.grow_as(entity, growth),
                None => self.grow(entity, &output, covered),
            };
        }
        if picked == Some(false) {
            // You've gone to something else: it waits in its place, without the keyboard.
            if self.focused_entity() == Some(entity) {
                self.drop_focus();
            }
            return;
        }
        if let Some(window) = fullscreen
            && !self.asked_for(entity, window)
        {
            return;
        }
        if self.may_be_moved() {
            self.open_up(entity);
        }
    }

    /// Nothing else has you: not a trip, not a window in your hands, not a choice.
    pub(crate) fn may_be_moved(&self) -> bool {
        !self.is_closing()
            && !self.travel.going()
            && !self.shell.drawer.is_open()
            && !self.switching()
            && !self.handling_a_window()
            && !self.seat.get_pointer().is_some_and(|p| p.is_grabbed())
    }

    /// A window asks for you through an activation token. `asked`: you did something to bring it.
    /// `pick`: the app you picked in the drawer that it answers.
    pub(crate) fn window_asks_for_you(&mut self, entity: Entity, asked: bool, pick: Option<u32>) {
        let entity = self.family_root(entity);
        if self.world.satisfies::<&Unplaced>(entity).unwrap_or(false) {
            // Not shown yet: `land_opened` decides.
            if asked {
                let _ = self.world.insert_one(entity, Asked);
            }
            if let Some(pick) = pick {
                let _ = self.world.insert_one(entity, PickedBy(pick));
                if self.villages.has(entity) && self.take_kept_place(entity) {
                    self.go_home(entity, 0.0);
                }
            }
            return;
        }
        if pick.is_some_and(|pick| self.picked_came_forward(entity, pick)) {
            return;
        }
        if !asked && self.fullscreen_here().is_some_and(|window| window != entity) {
            tracing::debug!("a window you didn't ask for stays behind the fullscreen one");
            return;
        }
        self.go_to_window(entity);
    }

    /// The one way to a window: you stand in front of its place, it comes to the glass with its
    /// group, and it, or its open dialog, has the keyboard. On the glass already, only the
    /// keyboard moves.
    pub(crate) fn go_to_window(&mut self, entity: Entity) {
        self.go_to_window_by(entity, None, self.travel());
    }

    /// `on` is the output it comes to, if that is settled.
    pub(crate) fn go_to_window_by(&mut self, entity: Entity, on: Option<usize>, travel: Travel) {
        let entity = self.family_root(entity);
        self.sync_active_view();
        if self.villages.has(entity) && !self.session_locked() {
            let own = self.glasses.monitor_of(entity).or(self.glasses.group_of(entity));
            let on = on.or(own.and_then(|name| self.outputs.index_of(name))).unwrap_or_else(|| self.coming_to(entity));
            if !self.on_glass(entity) {
                self.land_on_output(entity, on, travel);
            }
            if let Some(output) = self.outputs.get(on).map(|s| s.name().to_string()) {
                let filled = self.glasses.shown(&output).is_empty();
                self.glasses.focus(&output, entity);
                if let Some(other) = self.fullscreen_on(&output).filter(|other| *other != entity) {
                    self.step_out(other);
                }
                self.settle_glass();
                if filled {
                    self.hint_the_way_out(&output);
                }
            }
        } else if !self.is_raised(entity) {
            self.land_on(entity);
        }
        self.focus_entity(entity);
    }

    /// Whether you are at `entity` as you stood back from it, too far to read it.
    pub(crate) fn stood_back_from(&self, entity: Entity) -> bool {
        let on = self.landed_on.as_deref().and_then(|name| self.outputs.index_of(name)).unwrap_or(0);
        let (screens, pose) = (self.screens(), self.wgpu_state.body.place().pose);
        match (self.landing_window(entity), screens.get(on)) {
            (Some(window), Some(screen)) => !window.readable(&pose, screen),
            _ => false,
        }
    }

    /// The body output `index` is seen by.
    pub(crate) fn body_on(&mut self, index: usize) -> Option<&mut Body> {
        let own = self.independent() && self.outputs.get(index).is_some_and(|s| s.name() != self.outputs.active);
        match own {
            true => self.outputs.get_mut(index).map(|s| &mut s.view),
            false => Some(&mut self.wgpu_state.body),
        }
    }

    pub(crate) fn go_to_place(&mut self, place: Place) {
        let travel = self.travel();
        self.wgpu_state.body.go(place, travel);
    }

    /// Turns to face `point` without taking a step.
    pub(crate) fn look_at_point(&mut self, point: Vector3<f32>) {
        self.clear_glass_here();
        let (ahead, travel) = (self.pointer_ahead(), self.travel());
        self.wgpu_state.body.look_at(point, ahead, travel);
    }

    /// Turns by radians to the right and up.
    pub(crate) fn look_by(&mut self, right: f32, up: f32) {
        self.clear_glass_here();
        self.wgpu_state.body.look(right, up);
    }

    /// Walks so many world units, forward being the middle of the pointer's output.
    pub(crate) fn walk_by(&mut self, forward: f32, right: f32) {
        self.clear_glass_here();
        let (ahead, family) = (self.pointer_ahead(), self.wgpu_state.family());
        self.wgpu_state.body.walk(Walk { forward, right, ahead }, family);
    }

    /// The length of one step, in world units.
    pub(crate) fn step_length(&self) -> f32 {
        self.config.input.walk_speed.max(0.0) * STEP_S
    }

    /// Where you are, for `scene_state`.
    pub(crate) fn body_report(&self) -> serde_json::Value {
        let body = &self.wgpu_state.body;
        let pose = body.pose();
        serde_json::json!({
            "position": [pose.position.x, pose.position.y, pose.position.z],
            "heading": pose.heading.to_degrees(),
            "pitch": pose.pitch.to_degrees(),
            "state": body.state().name(),
            "moving": body.moving(),
            "window": body.place().window,
            "eye_height": self.wgpu_state.family().eye_height(),
        })
    }
}
