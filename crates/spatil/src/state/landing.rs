//! Getting in front of things: the one way a window is landed on, whoever asks, and where new ones open.

use cgmath::Vector3;
use hecs::Entity;
use smithay::utils::{Logical, Point};
use spatil_world::body::{Body, Place, Travel, Walk};
use spatil_world::landing::{self, Landing, Screen, Window};
use spatil_world::village::Destination;

use crate::outputs::{model_lens, symmetric_lens};
use crate::scene::WORLD_SCALE;
use crate::scene::animation::AnimSnapshot;
use crate::scene::components::{
    Asked, Maximized, Minimized, Presentation, Spotlight, Transform, Unplaced, WaylandSurface, WindowState,
};
use crate::state::SpatilState;

/// How long a step by key or by wheel notch takes at walking speed, in seconds.
const STEP_S: f32 = 0.15;

impl SpatilState {
    pub(crate) fn travel(&self) -> Travel {
        match self.config.animation.enabled {
            true => self.config.input.travel_mode().0,
            false => Travel::Fade,
        }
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

    /// Where `entity` rests, as something to land on. A maximized window is the whole screen it
    /// was fitted to, so its panels' share of that screen stays where it is.
    fn landing_window(&self, entity: Entity) -> Option<Window> {
        if let Ok(maximized) = self.world.get::<&Maximized>(entity) {
            let from = &maximized.from.pose;
            let (w, h) = self.primary_size();
            return Some(Window {
                centre: from.position + from.forward() * self.wgpu_state.working_distance(),
                rotation: from.rotation(),
                size: [w as f32 / WORLD_SCALE, h as f32 / WORLD_SCALE],
                pixel: 1.0 / WORLD_SCALE,
            });
        }
        let saved = self.world.get::<&Minimized>(entity).ok().map(|m| m.pose);
        let raised = self.world.get::<&Presentation>(entity).ok().filter(|p| p.state != WindowState::Ambient);
        let raised = raised.map(|p| (p.ambient, p.ambient_size.0.max(0) as u32));
        let AnimSnapshot { translation, rotation, scale, .. } = match saved.or(raised.map(|(pose, _)| pose)) {
            Some(pose) => self.back_from(entity, pose),
            None => self.resting(entity)?,
        };
        let width = match raised {
            Some((_, width)) => width,
            None => self.world.get::<&WaylandSurface>(entity).ok()?.size.0,
        };
        let pixel = if width == 0 { 1.0 / WORLD_SCALE } else { scale.x / width as f32 };
        Some(Window { centre: translation, rotation, size: [scale.x, scale.y], pixel })
    }

    /// Where landing on `entity` puts you, and on which output's glass it ends up: where you
    /// are if another output already shows it whole, else in front of it on the pointer's.
    fn landing_before(&self, entity: Entity) -> Option<(Landing, Window)> {
        let window = self.landing_window(entity)?;
        let screens = self.screens();
        let here = self.wgpu_state.body.place();
        let at_another = here.window.is_some_and(|id| self.entity_for_window_id(id) != Some(entity));
        if at_another
            && !self.independent()
            && !self.is_maximized(entity)
            && let Some(screen) = screens.iter().position(|screen| window.fills_its_part(&here.pose, screen))
        {
            return Some((Landing { pose: here.pose, screen }, window));
        }
        let on = match self.is_maximized(entity) {
            true => 0,
            false => self.outputs.index_at(self.pointer_location).unwrap_or(0),
        };
        let landing = (!screens.is_empty()).then(|| landing::land(&window, &screens, on, self.wgpu_state.family()))?;
        Some((landing, window))
    }

    /// The place in front of a window with an address, on the output you last landed on.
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

    /// Travels to the front of `entity`, on the pointer's output where that can be.
    pub(crate) fn land_on(&mut self, entity: Entity) {
        let entity = self.family_root(entity);
        // A raised window is already in front of you.
        if self.is_raised(entity) {
            return;
        }
        self.sync_active_view();
        if let Some((landing, window)) = self.landing_before(entity) {
            self.go_and_land(entity, landing, &window);
        }
    }

    /// Turns until the focused window is on the monitor after the one it is on.
    pub(crate) fn turn_to_next_monitor(&mut self) {
        let Some(entity) = self.focused_entity().map(|e| self.family_root(e)) else { return };
        let screens = self.screens();
        if screens.len() < 2 || self.busy_with_a_window() || self.is_maximized(entity) || self.is_minimized(entity) {
            return;
        }
        let id = self.world.get::<&WaylandSurface>(entity).ok().map(|s| s.window_id);
        let at_it = self.wgpu_state.body.place().window == id;
        let landed = self.landed_on.as_deref().filter(|_| at_it).and_then(|name| self.outputs.index_of(name));
        let on = landed.or_else(|| self.outputs.index_at(self.pointer_location)).unwrap_or(0);
        let Some(window) = self.landing_window(entity) else { return };
        let landing = landing::land(&window, &screens, (on + 1) % screens.len(), self.wgpu_state.family());
        if landing.screen == on {
            return self.familiar.show_hint("This window stands too low for the next monitor");
        }
        self.go_and_land(entity, landing, &window);
    }

    fn go_and_land(&mut self, entity: Entity, landing: Landing, window: &Window) {
        let travel = self.travel();
        let Ok(id) = self.world.get::<&WaylandSurface>(entity).map(|s| s.window_id) else {
            return;
        };
        self.landed_on = self.outputs.get(landing.screen).map(|s| s.name().to_string());
        if let Some(body) = self.body_on(landing.screen) {
            body.land(landing.pose, window, id, travel);
        }
    }

    /// Gives a window not shown yet its place, now that it has a size: the next free one where
    /// you are, on the floor the pointer's output shows, or a new village in front of you.
    pub(crate) fn place_opening(&mut self, entity: Entity) {
        if !self.world.satisfies::<&Unplaced>(entity).unwrap_or(false)
            || self.is_dialog(entity)
            || self.villages.address_of(entity).is_some()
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
        let to = match self.whereabouts(&place, screen.centre) {
            Destination::Place(near) => Destination::Place(self.villages.next_free(near, &floors)),
            Destination::Land { square, number, .. } => Destination::Land { square, floor: floors[0], number },
        };
        self.settle_at(entity, to);
        self.go_home(entity, 0.0);
    }

    /// A new window shows: you go to it, unless you're in the middle of something.
    pub(crate) fn land_opened(&mut self, entity: Entity) {
        self.place_opening(entity);
        if self.world.remove_one::<Unplaced>(entity).is_err()
            || self.world.satisfies::<&Spotlight>(entity).unwrap_or(false)
        {
            return;
        }
        let raised = self.raised_here();
        if self.is_dialog(entity) {
            if raised.is_some_and(|(window, _)| window == self.family_root(entity)) {
                self.focus_entity(entity);
            }
            return;
        }
        if let Some((window, _)) = raised {
            if window == entity || !self.asked_for(entity, window) {
                return;
            }
            self.step_out(window);
        }
        if self.may_be_moved() {
            self.land_on(entity);
            self.focus_entity(entity);
        }
    }

    /// Nothing else has you: not a trip, not a window in your hands. One raised on another
    /// output is no reason to stay.
    fn may_be_moved(&self) -> bool {
        !self.travel.going()
            && !self.handling_a_window()
            && self.raised_here().is_none()
            && !self.seat.get_pointer().is_some_and(|p| p.is_grabbed())
    }

    /// A window asks for you through an activation token. `asked`: you did something to bring it.
    pub(crate) fn window_asks_for_you(&mut self, entity: Entity, asked: bool, launched: bool) {
        let entity = self.family_root(entity);
        if self.world.satisfies::<&Unplaced>(entity).unwrap_or(false) {
            // Not shown yet: `land_opened` decides.
            if asked {
                let _ = self.world.insert_one(entity, Asked);
            }
            return;
        }
        let raised = self.raised_here().map(|(window, _)| window).filter(|window| *window != entity);
        match raised {
            Some(_) if !asked => {
                tracing::debug!("a window you didn't ask for stays behind the raised one");
            }
            Some(window) => {
                self.step_out(window);
                self.go_to_window(entity);
            }
            None if launched => self.go_to_window(entity),
            None => self.activate_window(entity),
        }
    }

    /// Lands on a window and gives it the keyboard, or its open dialog.
    pub(crate) fn go_to_window(&mut self, entity: Entity) {
        let entity = self.family_root(entity);
        self.land_on(entity);
        if !self.restore_window(entity) {
            self.focus_entity(entity);
        }
    }

    /// The body output `index` is seen by.
    fn body_on(&mut self, index: usize) -> Option<&mut Body> {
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
        let (ahead, travel) = (self.pointer_ahead(), self.travel());
        self.wgpu_state.body.look_at(point, ahead, travel);
    }

    /// Turns by radians to the right and up.
    pub(crate) fn look_by(&mut self, right: f32, up: f32) {
        self.wgpu_state.body.look(right, up);
    }

    /// Walks so many world units, forward being the middle of the pointer's output.
    pub(crate) fn walk_by(&mut self, forward: f32, right: f32) {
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
