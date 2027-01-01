use cgmath::Vector3;
use hecs::Entity;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::shell::xdg::ToplevelSurface;
use spatil_world::animation::Easing;
use spatil_world::body::Pose;

use crate::scene::WORLD_SCALE;
use crate::scene::animation::{self, AnimSnapshot, OnComplete};
use crate::scene::components::{
    Modal, ModalDim, OnGlass, Opening, Popup, Presentation, SteppedOut, Tethered, Transform, Transient, WaylandSurface, WindowState,
};
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::jobs::step_to;

impl SpatilState {
    /// The focused window's family root: window actions on a dialog act on its window.
    pub fn focused_entity(&self) -> Option<Entity> {
        let focused = self.seat.get_keyboard()?.current_focus()?;
        let root = self.root_surface(&focused);
        self.world
            .query::<&WaylandSurface>()
            .iter()
            .find(|(_, s)| s.id == root.id() && !s.closing)
            .map(|(entity, _)| self.family_root(entity))
    }

    pub fn focus_entity(&mut self, entity: Entity) {
        if self.session_locked() {
            return;
        }
        let entity = self.modal_dialog_of(entity).unwrap_or(entity);
        let Some(surface) = self
            .world
            .get::<&WaylandSurface>(entity)
            .ok()
            .map(|s| s.surface.clone())
        else {
            return;
        };
        if let Some(keyboard) = self.seat.get_keyboard() {
            let serial = SERIAL_COUNTER.next_serial();
            keyboard.set_focus(self, Some(surface.clone()), serial);
        }
        self.ask_for_a_sign(&surface);
    }

    /// Leaves no window with the keyboard.
    pub(crate) fn drop_focus(&mut self) {
        use smithay::input::SeatHandler;
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        if keyboard.current_focus().is_some() {
            keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
            // Smithay reports a new focus, never the loss of one.
            self.focus_changed(&self.seat.clone(), None);
        }
    }

    /// Every fullscreen window, with its output.
    pub(crate) fn fullscreen_windows(&self) -> Vec<(Entity, String)> {
        self.world
            .query::<(&Presentation, &WaylandSurface)>()
            .iter()
            .filter(|(_, (p, s))| p.state == WindowState::Fullscreen && !s.closing)
            .map(|(entity, (p, _))| (entity, p.output.clone()))
            .collect()
    }

    pub(crate) fn is_fullscreen(&self, entity: Entity) -> bool {
        self.world.get::<&Presentation>(entity).is_ok_and(|p| p.state == WindowState::Fullscreen)
    }

    pub(crate) fn fullscreen_on(&self, output: &str) -> Option<Entity> {
        self.fullscreen_windows().into_iter().find(|(_, on)| on == output).map(|(window, _)| window)
    }

    /// Nothing but it is drawn on `output`. One that still opens leaves the rest in sight.
    pub(crate) fn fullscreen_covers(&self, output: &str) -> bool {
        self.fullscreen_windows().iter().any(|(window, on)| on == output && !self.is_opening(*window))
    }

    /// The fullscreen window that hides the world where you are: on the pointer's output.
    pub(crate) fn fullscreen_here(&self) -> Option<Entity> {
        self.fullscreen_on(&self.glass_here())
    }

    /// The same, else one on any output.
    pub(crate) fn fullscreen_window(&self) -> Option<Entity> {
        self.fullscreen_here().or_else(|| self.fullscreen_windows().first().map(|(window, _)| *window))
    }

    /// Over the world rather than at its place in it.
    pub(crate) fn is_raised(&self, entity: Entity) -> bool {
        self.on_glass(entity) || self.world.satisfies::<&Presentation>(entity).unwrap_or(false)
    }

    /// How far over the world a window is for someone at `output`: 0 in the world, more for what
    /// is drawn later. None if it isn't in sight from there.
    pub(crate) fn over_the_world(&self, window: Entity, output: &str) -> Option<u8> {
        let window = self.family_root(window);
        let presentation = self.world.get::<&Presentation>(window).ok().map(|p| (p.state, p.output.clone()));
        let rank = match presentation.as_ref().map(|(state, _)| state) {
            Some(WindowState::Spotlit) => 3,
            Some(WindowState::Fullscreen) => 2,
            None if self.on_glass(window) => 1,
            None if self.is_leaving(window) => return None,
            None => return Some(0),
        };
        let own = || presentation.map(|(_, on)| on).or(self.world.get::<&OnGlass>(window).ok().map(|on| on.output.clone()));
        let covered = rank == 1 && self.fullscreen_on(output).is_some();
        (!covered && (!self.independent() || own().as_deref() == Some(output))).then_some(rank)
    }

    /// The output a window is raised on: the one it asked for, the one it is already on, else the
    /// one under the pointer. In mirror every output shows the primary's view.
    fn raise_output(&self, entity: Entity, requested: Option<String>) -> String {
        if self.config.outputs.model_mode().0 == spatil_config::OutputModel::Mirror {
            return self.glass_here();
        }
        let known = |name: &String| self.outputs.by_name(name).is_some();
        requested
            .filter(known)
            .or_else(|| self.world.get::<&Presentation>(entity).ok().map(|p| p.output.clone()).filter(known))
            .or_else(|| self.world.get::<&OnGlass>(entity).ok().map(|on| on.output.clone()).filter(known))
            .unwrap_or_else(|| self.glass_here())
    }

    /// Output `name`'s size and the centre of its slice of the image plane at distance 1.
    pub(crate) fn output_slice(&self, name: &str) -> ((f64, f64), [f32; 2]) {
        let Some(slot) = self.outputs.by_name(name).or(self.outputs.primary()) else {
            return (self.primary_size(), [0.0, 0.0]);
        };
        let is_primary = self.outputs.primary().is_some_and(|p| p.name() == slot.name());
        let primary = self.outputs.primary().map_or(slot.rect(), |p| p.rect());
        let lens = crate::outputs::model_lens(self.config.outputs.model_mode().0, self.wgpu_state.eye.fovy, primary, slot.rect(), is_primary);
        (slot.size(), lens.map_or([0.0, 0.0], |[l, r, b, t]| [(l + r) / 2.0, (b + t) / 2.0]))
    }

    pub fn spotlit_windows(&self) -> Vec<Entity> {
        self.world
            .query::<(&Presentation, &WaylandSurface)>()
            .iter()
            .filter(|(_, (p, s))| p.state == WindowState::Spotlit && !s.closing)
            .map(|(entity, _)| entity)
            .collect()
    }

    /// Whether `entity`, going fullscreen by itself, would cover a fullscreen window you're using.
    pub(crate) fn would_cover_unasked(&mut self, entity: Entity, output: Option<String>) -> bool {
        let output = self.raise_output(entity, output);
        match self.fullscreen_on(&output) {
            Some(raised) if raised != entity && self.focused_entity() != Some(entity) => !self.asked_for(entity, raised),
            _ => self.picked_comes_up(entity) == Some(false),
        }
    }

    /// Ends fullscreen because you're going to another window: coming back makes it fullscreen again.
    pub(crate) fn step_out(&mut self, entity: Entity) {
        self.return_to_ambient(entity);
        let _ = self.world.insert_one(entity, SteppedOut);
    }

    pub fn toggle_fullscreen(&mut self) {
        match self.fullscreen_window() {
            Some(entity) => self.return_to_ambient(entity),
            None => {
                if let Some(entity) = self.focused_entity() {
                    self.go_fullscreen(entity, None);
                }
            }
        }
    }

    /// You step inside: it covers its output, over its tile, and hides the world.
    pub fn go_fullscreen(&mut self, entity: Entity, output: Option<String>) {
        let output = self.raise_output(entity, output);
        if let Some(other) = self.fullscreen_on(&output).filter(|other| *other != entity) {
            self.step_out(other);
        }
        if !self.present(entity, WindowState::Fullscreen, output.clone()) {
            return;
        }
        // The world behind can't be reached; further drags are refused by `world_is_modal`.
        self.cancel_drag();
        if self.villages.has(entity) {
            self.glasses.show_on(&output, entity);
            self.settle_glass();
        }
        self.size_presented(entity);
        self.focus_entity(entity);
        self.glide_to_presented(entity);
    }

    /// Brings an app's settings up in front of you, at their own size.
    pub(crate) fn spotlight(&mut self, entity: Entity) {
        let output = self.raise_output(entity, None);
        if self.present(entity, WindowState::Spotlit, output) {
            self.focus_entity(entity);
            self.glide_to_presented(entity);
        }
    }

    fn present(&mut self, entity: Entity, state: WindowState, output: String) -> bool {
        let saved = self.world.get::<&Presentation>(entity).ok().map(|p| p.ambient);
        let Some(ambient) = saved.or_else(|| self.resting(entity)) else { return false };
        self.world.insert_one(entity, Presentation { state, ambient, output }).is_ok()
    }

    /// Tells a fullscreen window its output's size.
    pub(crate) fn size_presented(&mut self, entity: Entity) {
        let output = self.world.get::<&Presentation>(entity).ok().filter(|p| p.state == WindowState::Fullscreen).map(|p| p.output.clone());
        let (Some(output), Some(toplevel)) = (output, self.toplevel_for(entity)) else { return };
        let (w, h) = self.output_slice(&output).0;
        toplevel.with_pending_state(|state| {
            state.size = Some(((w as i32).max(1), (h as i32).max(1)).into());
            state.states.set(xdg_toplevel::State::Fullscreen);
        });
        toplevel.send_configure();
    }

    fn glide_to_presented(&mut self, entity: Entity) {
        let Ok(output) = self.world.get::<&Presentation>(entity).map(|p| p.output.clone()) else { return };
        let pose = self.body_of(&output).place().pose;
        if let Some(end) = self.raised_pose(entity, &pose) {
            self.tween_to(entity, end);
        }
    }

    /// Ends fullscreen or a spotlight: back to its tile, or its place.
    pub fn return_to_ambient(&mut self, entity: Entity) {
        let Ok(Presentation { state, ambient, .. }) = self.world.remove_one::<Presentation>(entity) else {
            return;
        };
        if self.on_glass(entity) {
            return self.fit_tile(entity);
        }
        if state == WindowState::Fullscreen
            && let Some(toplevel) = self.toplevel_for(entity)
        {
            let tile = self.glass_area(&self.glass_here());
            self.ask_to_fill(&toplevel, &OnGlass { output: String::new(), tile });
        }
        self.tween_to(entity, self.back_from(entity, ambient));
    }

    /// A click beside an app's settings puts them away.
    pub fn dismiss_on_backdrop(&mut self, hit: Option<Entity>) {
        let window = hit.map(|entity| self.family_root(self.window_entity(entity)));
        for entity in self.spotlit_windows() {
            if window == Some(entity) {
                continue;
            }
            match self.world.satisfies::<&Transient>(entity).unwrap_or(false) {
                true => self.close_window(entity),
                false => self.return_to_ambient(entity),
            }
        }
    }

    pub fn scene_report(&self) -> serde_json::Value {
        let pointer = self.pointer_location;
        let hit = crate::input::raycast::raycast_entity(self, pointer);
        let focus = self
            .seat
            .get_pointer()
            .and_then(|p| p.current_focus())
            .map(|s| format!("{:?}", s.id()));

        let windows: Vec<serde_json::Value> = self
            .world
            .query::<(&Transform, &WaylandSurface)>()
            .iter()
            .map(|(entity, (transform, surface))| {
                let state = self
                    .world
                    .get::<&Presentation>(entity)
                    .map(|p| format!("{:?}", p.state))
                    .unwrap_or_else(|_| if self.on_glass(entity) { "Focused" } else { "Ambient" }.to_string());
                serde_json::json!({
                    "entity": format!("{entity:?}"),
                    "window_id": surface.window_id,
                    "state": state,
                    "address": self.address_report(entity),
                    "alone": self.alone_report(entity),
                    "glass": self.tile_report(entity),
                    "parent": self.world.get::<&Tethered>(entity).ok()
                        .and_then(|t| self.world.get::<&WaylandSurface>(t.parent).ok().map(|s| s.window_id)),
                    "modal": self.world.satisfies::<&Modal>(entity).unwrap_or(false),
                    "dimmed": self.world.get::<&ModalDim>(entity).map(|d| d.0).unwrap_or(0.0),
                    "scale": [transform.scale.x, transform.scale.y],
                    "opacity": transform.opacity,
                    "leaving": self.is_leaving(entity),
                    "visible": surface.visible,
                    "closing": surface.closing,
                    "size": [surface.size.0, surface.size.1],
                    "at": [transform.translation.x, transform.translation.y, transform.translation.z],
                    "seen_by": self.outputs.iter()
                        // A window edge on the seam touches both views with no area.
                        .filter(|o| crate::outputs::quad_view_fraction(transform.world_matrix, o.camera.build_view_projection_matrix()) > 1e-4)
                        .map(|o| o.name().to_string())
                        .collect::<Vec<_>>(),
                    "subsurface": self.world.get::<&Popup>(entity).ok().and_then(|p| {
                        p.sub.as_ref().map(|sub| serde_json::json!({ "place": sub.place, "offset": [p.offset.0, p.offset.1] }))
                    }),
                })
            })
            .collect();

        serde_json::json!({
            "pointer": [pointer.x, pointer.y],
            "contact": self.contact_at(pointer).map(|c| c.report()),
            "cursor_corners": self.wgpu_state.cursor_draw.as_ref().or(self.wgpu_state.cursor_plane_draw.as_ref()).map(|d| d.corners),
            "cursor_on_plane": self.wgpu_state.cursor_plane_draw.is_some(),
            "pointer_focus": focus,
            "under_cursor": hit.as_ref().map(|h| format!("{:?}", h.entity)),
            "under_cursor_local": hit.as_ref().map(|h| [h.local_point.x, h.local_point.y]),
            "spotlit": self.spotlit_windows().iter().map(|e| format!("{e:?}")).collect::<Vec<_>>(),
            "fullscreen": self.fullscreen_window().and_then(|e| self.world.get::<&WaylandSurface>(e).ok().map(|s| s.window_id)),
            "glass": self.glass_report(),
            "ime_popup": self.ime_popup_rect(),
            "lid_closed": self.lid_closed,
            "idle_inhibitors": self.idle_inhibitors_report(),
            "outputs": self.outputs_report(),
            "body": self.body_report(),
            "workspace": self.village_here(),
            "workspaces": self.villages_report(),
            "chooser": self.shell.chooser_report(),
            "drag": self.drag_report(),
            "names": self.names_report(),
            "switch_candidate": self.switch_candidate().0,
            "switch_workspace": self.switch_candidate().1,
            "choosing": self.switching.as_ref().is_some_and(|s| s.choosing()),
            "opening": self.opening_report(),
            "waiting": self.waiting_report(),
            "frozen": self.frozen_report(),
            "focused": self.focused_window()
                .and_then(|e| self.world.get::<&WaylandSurface>(e).ok().map(|s| s.window_id)),
            "windows": windows,
            "order": self.window_order().iter().filter_map(|e| {
                self.world.get::<&WaylandSurface>(*e).ok().map(|s| s.window_id)
            }).collect::<Vec<_>>(),
        })
    }

    pub(crate) fn presented_pose(&self, entity: Entity, presentation: &Presentation, pose: &Pose) -> Option<AnimSnapshot> {
        let surface = self.world.get::<&WaylandSurface>(entity).ok()?.size;
        let ((_, h), centre) = self.output_slice(&presentation.output);
        let (height, fill) = match presentation.state {
            WindowState::Fullscreen => (h as f32, 1.0),
            _ => (surface.1.max(1) as f32, self.config.shell.spotlight_fill.clamp(0.1, 1.0)),
        };
        // Every output's logical pixel spans the same angle: a fill of this output's height is
        // a fill of the primary's scaled by the heights.
        let fill = fill * (h / self.primary_size().1.max(1.0)) as f32;
        let now = self.world.get::<&Transform>(entity).ok().map(|t| t.scale)?;
        Some(AnimSnapshot {
            translation: self.wgpu_state.fit_placement(height / WORLD_SCALE, fill, centre, pose),
            rotation: pose.rotation(),
            scale: self.natural_scale(entity).unwrap_or(now),
            opacity: 1.0,
        })
    }

    /// Where it rests, or is on the way to.
    pub(crate) fn resting(&self, entity: Entity) -> Option<AnimSnapshot> {
        self.home(entity).or_else(|| animation::resting_pose(&self.world, entity))
    }

    /// One unit a thousand of its buffer's pixels. None before its first.
    fn natural_scale(&self, entity: Entity) -> Option<Vector3<f32>> {
        let (w, h) = self.world.get::<&WaylandSurface>(entity).ok()?.size;
        (w > 0 && h > 0).then(|| Vector3::new(w as f32 / WORLD_SCALE, h as f32 / WORLD_SCALE, 1.0))
    }

    /// Where a window sets out from: where it is, or, with less motion, its end, to fade in there.
    pub(crate) fn glides_from(&self, start: AnimSnapshot, end: &AnimSnapshot) -> AnimSnapshot {
        match self.config.reduced_motion() && !start.is_at(end) {
            true => end.unseen(),
            false => start,
        }
    }

    pub(crate) fn tween_to(&mut self, entity: Entity, end: AnimSnapshot) {
        // One that is opening goes to wherever it belongs by itself, and one it replaces stays.
        if self.is_opening(entity) && self.is_raised(entity) || self.is_leaving(entity) {
            return;
        }
        let _ = self.world.remove_one::<Opening>(entity);
        let Ok(start) = self.world.get::<&Transform>(entity).map(|t| AnimSnapshot::of(&t)) else {
            return;
        };
        if !self.config.animation.enabled {
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
                end.apply_to(transform);
            }
            return;
        }
        let duration = self.config.animation.open_ms;
        let start = self.glides_from(start, &end);
        animation::tween_entity(
            &mut self.world,
            entity,
            start,
            end,
            duration,
            Easing::EaseOutCubic,
            OnComplete::Remove,
        );
    }

    /// Asks the client to close; the window leaves when it destroys its toplevel.
    pub fn close_window(&mut self, entity: Entity) {
        if let Some(toplevel) = self.toplevel_for(entity) {
            self.ask_to_close(&toplevel);
        }
    }

    pub(crate) fn toplevel_for(&self, entity: Entity) -> Option<ToplevelSurface> {
        let surface_id = self.world.get::<&WaylandSurface>(entity).ok()?.id.clone();
        self.toplevels
            .iter()
            .find(|t| t.wl_surface().id() == surface_id)
            .cloned()
    }

    pub fn entity_for_window_id(&self, window_id: u32) -> Option<Entity> {
        self.world
            .query::<&WaylandSurface>()
            .iter()
            .find(|(_, s)| s.window_id == window_id && !s.closing && window_id != crate::scene::components::POPUP_WINDOW_ID)
            .map(|(entity, _)| entity)
    }

    /// A spotlit window dims the world on its own output.
    pub fn tick_backdrop(&mut self, dt_ms: f32) -> Next {
        let mut changes = false;
        let dimming: Vec<String> = self
            .world
            .query::<(&Presentation, &WaylandSurface)>()
            .iter()
            .filter(|(_, (p, s))| p.state == WindowState::Spotlit && !s.closing)
            .map(|(_, (p, _))| p.output.clone())
            .collect();
        let step = if self.config.animation.enabled { dt_ms / self.config.animation.open_ms.max(1.0) } else { 1.0 };
        let names: Vec<String> = self.outputs.iter().map(|s| s.name().to_string()).collect();
        let dims = &mut self.wgpu_state.backdrop_dim;
        dims.retain(|name, _| names.contains(name));
        for name in names {
            let target = if dimming.contains(&name) { 1.0 } else { 0.0 };
            let current = dims.entry(name).or_insert(0.0);
            changes |= step_to(current, target, step);
        }
        Next::moving(changes)
    }
}
