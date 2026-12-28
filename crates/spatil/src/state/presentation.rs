use cgmath::Vector3;
use hecs::Entity;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::shell::xdg::ToplevelSurface;
use spatil_world::animation::Easing;
use spatil_world::body::Pose;

use crate::scene::WORLD_SCALE;
use crate::scene::animation::{self, AnimSnapshot, OnComplete, Tween};
use crate::scene::components::{
    Maximized, Minimized, Modal, ModalDim, Popup, Presentation, SteppedOut, Tethered, Transform, Transient, WaylandSurface,
    WindowState,
};
use crate::state::SpatilState;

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
            keyboard.set_focus(self, Some(surface), serial);
        }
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

    /// Every Presented or Fullscreen window, with the output it is raised on.
    pub fn modal_windows(&self) -> Vec<(Entity, WindowState, String)> {
        self.world
            .query::<(&Presentation, &WaylandSurface)>()
            .iter()
            .filter(|(_, (p, s))| matches!(p.state, WindowState::Presented | WindowState::Fullscreen) && !s.closing)
            .map(|(entity, (p, _))| (entity, p.state, p.output.clone()))
            .collect()
    }

    pub fn modal_on(&self, output: &str) -> Option<(Entity, WindowState)> {
        self.modal_windows().into_iter().find(|m| m.2 == output).map(|(e, s, _)| (e, s))
    }

    /// The modal window on the output under the pointer, else any.
    pub fn modal_window(&self) -> Option<(Entity, WindowState)> {
        let modal = self.modal_windows();
        let here = self.outputs.at(self.pointer_location).map(|s| s.name().to_string());
        modal.iter().find(|m| Some(&m.2) == here.as_ref()).or(modal.first()).map(|(e, s, _)| (*e, *s))
    }

    /// The output a window is raised on: the one it asked for, the one it is already raised
    /// on, else the one under the pointer. In mirror every output shows the primary's view.
    fn raise_output(&self, entity: Entity, requested: Option<String>) -> String {
        let primary = || self.outputs.primary().map(|p| p.name().to_string()).unwrap_or_default();
        if self.config.outputs.model_mode().0 == spatil_config::OutputModel::Mirror {
            return primary();
        }
        let known = |name: &String| self.outputs.by_name(name).is_some();
        requested
            .filter(known)
            .or_else(|| self.world.get::<&Presentation>(entity).ok().map(|p| p.output.clone()).filter(known))
            .or_else(|| self.outputs.at(self.pointer_location).map(|s| s.name().to_string()))
            .unwrap_or_else(primary)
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

    /// The window that hides the world, or dims it, where you are: on the pointer's output.
    pub(crate) fn raised_here(&self) -> Option<(Entity, WindowState)> {
        match self.config.outputs.model_mode().0 {
            spatil_config::OutputModel::Mirror => self.modal_window(),
            _ => self.modal_on(self.outputs.at(self.pointer_location).or(self.outputs.primary())?.name()),
        }
    }

    /// Whether `entity`, going fullscreen by itself, would cover a raised window you're using.
    pub(crate) fn would_cover_unasked(&mut self, entity: Entity, output: Option<String>) -> bool {
        let output = self.raise_output(entity, output);
        match self.modal_on(&output) {
            Some((raised, _)) if raised != entity && self.focused_entity() != Some(entity) => !self.asked_for(entity, raised),
            _ => false,
        }
    }

    /// Puts a raised window back in the world because you're going to another one.
    pub(crate) fn step_out(&mut self, entity: Entity) {
        let fullscreen = self.world.get::<&Presentation>(entity).is_ok_and(|p| p.state == WindowState::Fullscreen);
        self.return_to_ambient(entity);
        if fullscreen {
            let _ = self.world.insert_one(entity, SteppedOut);
        }
    }

    /// Keeps raised windows filling their outputs while you move.
    pub(crate) fn carry_raised(&mut self) {
        for (entity, state, output) in self.modal_windows() {
            let body = self.body_of(&output);
            if !body.moving() {
                continue;
            }
            let height = self.raised_size(state, &output).1;
            let carried = self.raised_snapshot(entity, state, height, &output, body.pose());
            if let Ok((transform, tween)) = self.world.query_one_mut::<(&mut Transform, Option<&mut Tween>)>(entity) {
                match tween {
                    Some(tween) => (tween.end.translation, tween.end.rotation) = (carried.translation, carried.rotation),
                    None => (transform.translation, transform.rotation) = (carried.translation, carried.rotation),
                }
            }
        }
    }

    pub fn anything_raised(&self) -> bool {
        self.modal_window().is_some() || !self.spotlit_windows().is_empty()
    }

    pub fn toggle_present(&mut self) {
        match self.modal_window() {
            Some((entity, WindowState::Presented)) => self.return_to_ambient(entity),
            Some((entity, _)) => {
                self.return_to_ambient(entity);
                if let Some(focused) = self.focused_entity() {
                    self.raise_window(focused, WindowState::Presented);
                }
            }
            None => {
                if let Some(entity) = self.focused_entity() {
                    self.raise_window(entity, WindowState::Presented);
                }
            }
        }
    }

    pub fn toggle_fullscreen(&mut self) {
        match self.modal_window() {
            Some((entity, WindowState::Fullscreen)) => self.return_to_ambient(entity),
            Some((entity, _)) => {
                // Same window: restoring to Ambient in between would race the
                // size configure.
                self.raise_window(entity, WindowState::Fullscreen);
            }
            None => {
                if let Some(entity) = self.focused_entity() {
                    self.raise_window(entity, WindowState::Fullscreen);
                }
            }
        }
    }

    pub fn dismiss_modal(&mut self) -> bool {
        match self.modal_window() {
            Some((entity, _)) => {
                self.return_to_ambient(entity);
                true
            }
            None => false,
        }
    }

    pub fn raise_window(&mut self, entity: Entity, target: WindowState) {
        self.raise_window_on(entity, target, None);
    }

    pub fn raise_window_on(&mut self, entity: Entity, target: WindowState, output: Option<String>) {
        let Some(surface) = self.toplevel_for(entity) else {
            return;
        };
        let output = self.raise_output(entity, output);
        let spotlight = target == WindowState::Spotlit;
        if !spotlight
            && let Some((other, _)) = self.modal_on(&output)
            && other != entity
        {
            self.step_out(other);
        }

        let saved = self.world.get::<&Presentation>(entity).ok().map(|p| (p.ambient, p.ambient_size));
        let (ambient, ambient_size) = match saved {
            Some(saved) => saved,
            None => {
                let Some(resting) = self.resting(entity) else {
                    return;
                };
                (resting, self.configured_size(&surface))
            }
        };

        let height = if spotlight {
            self.natural_height(entity)
        } else {
            let (width, height) = self.raised_size(target, &output);
            let fullscreen = target == WindowState::Fullscreen;
            surface.with_pending_state(|state| {
                state.size = Some((width, height).into());
                if fullscreen {
                    state.states.set(xdg_toplevel::State::Fullscreen);
                } else {
                    state.states.unset(xdg_toplevel::State::Fullscreen);
                }
            });
            surface.send_configure();
            height
        };

        let _ = self.world.insert_one(
            entity,
            Presentation { state: target, ambient, ambient_size, output: output.clone() },
        );
        if !spotlight {
            // The world behind is modal; further drags are refused by `world_is_modal`.
            self.cancel_drag();
        }
        self.focus_entity(entity);

        let end = self.raised_snapshot(entity, target, height, &output, &self.body_of(&output).place().pose);
        self.tween_to(entity, end);
    }

    /// Re-poses every raised window after the outputs' layout or model changed.
    pub(crate) fn repose_raised(&mut self) {
        let raised: Vec<(Entity, WindowState, String)> = self
            .world
            .query::<(&Presentation, &WaylandSurface)>()
            .iter()
            .filter(|(_, (p, s))| p.state != WindowState::Ambient && !s.closing)
            .map(|(entity, (p, _))| (entity, p.state, p.output.clone()))
            .collect();
        for (entity, state, output) in raised {
            self.raise_window_on(entity, state, Some(output));
        }
    }

    pub fn return_to_ambient(&mut self, entity: Entity) {
        let Ok(presentation) = self.world.get::<&Presentation>(entity).map(|p| {
            (p.state, p.ambient, p.ambient_size)
        }) else {
            return;
        };
        let (state, ambient, ambient_size) = presentation;
        if state == WindowState::Ambient {
            return;
        }

        if state != WindowState::Spotlit
            && let Some(surface) = self.toplevel_for(entity)
        {
            surface.with_pending_state(|state| {
                state.size = Some(ambient_size.into());
                state.states.unset(xdg_toplevel::State::Fullscreen);
            });
            surface.send_configure();
        }

        let _ = self.world.remove_one::<Presentation>(entity);
        self.tween_to(entity, self.back_from(entity, ambient));
    }

    pub fn dismiss_on_backdrop(&mut self, hit: Option<Entity>) -> bool {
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
        let here = self.outputs.at(self.pointer_location).map(|s| s.name().to_string()).unwrap_or_default();
        let Some((raised, _)) = self.modal_on(&here) else {
            return false;
        };
        if window == Some(raised) {
            return false;
        }
        self.return_to_ambient(raised);
        true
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
                    .unwrap_or_else(|_| "Ambient".to_string());
                serde_json::json!({
                    "entity": format!("{entity:?}"),
                    "window_id": surface.window_id,
                    "state": state,
                    "address": self.address_report(entity),
                    "alone": self.alone_report(entity),
                    "maximized": self.world.satisfies::<&Maximized>(entity).unwrap_or(false),
                    "minimized": self.world.satisfies::<&Minimized>(entity).unwrap_or(false),
                    "parent": self.world.get::<&Tethered>(entity).ok()
                        .and_then(|t| self.world.get::<&WaylandSurface>(t.parent).ok().map(|s| s.window_id)),
                    "modal": self.world.satisfies::<&Modal>(entity).unwrap_or(false),
                    "dimmed": self.world.get::<&ModalDim>(entity).map(|d| d.0).unwrap_or(0.0),
                    "scale": [transform.scale.x, transform.scale.y],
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
            "modal": self.modal_window().map(|(e, s)| format!("{e:?} {s:?}")),
            "ime_popup": self.ime_popup_rect(),
            "lid_closed": self.lid_closed,
            "idle_inhibitors": self.idle_inhibitors_report(),
            "outputs": self.outputs_report(),
            "body": self.body_report(),
            "workspace": self.village_here(),
            "workspaces": self.villages_report(),
            "chooser": self.familiar.chooser_report(),
            "drag": self.drag_report(),
            "names": self.names_report(),
            "switch_candidate": self.switching.as_ref().and_then(|s| s.session.candidate())
                .and_then(|e| self.world.get::<&WaylandSurface>(e).ok().map(|s| s.window_id)),
            "focused": self.focused_window()
                .and_then(|e| self.world.get::<&WaylandSurface>(e).ok().map(|s| s.window_id)),
            "windows": windows,
            "order": self.window_order().iter().filter_map(|e| {
                self.world.get::<&WaylandSurface>(*e).ok().map(|s| s.window_id)
            }).collect::<Vec<_>>(),
        })
    }

    fn natural_height(&self, entity: Entity) -> i32 {
        self.world
            .get::<&WaylandSurface>(entity)
            .map(|s| s.size.1 as i32)
            .unwrap_or(0)
            .max(1)
    }

    fn raised_size(&self, target: WindowState, output: &str) -> (i32, i32) {
        let (w, h) = { let ((w, h), _) = self.output_slice(output); (w as f32, h as f32) };
        let fill = match target {
            WindowState::Fullscreen => 1.0,
            _ => self.config.input.present_fill.clamp(0.1, 1.0),
        };
        (((w * fill) as i32).max(1), ((h * fill) as i32).max(1))
    }

    fn raised_snapshot(&self, entity: Entity, target: WindowState, height_px: i32, output: &str, pose: &Pose) -> AnimSnapshot {
        let fill = match target {
            WindowState::Fullscreen => 1.0,
            WindowState::Spotlit => self.config.shell.spotlight_fill.clamp(0.1, 1.0),
            _ => self.config.input.present_fill.clamp(0.1, 1.0),
        };
        let height = height_px as f32 / WORLD_SCALE;
        // Every output's logical pixel spans the same angle: a fill of this output's height is
        // a fill of the primary's scaled by the heights.
        let ((_, h), centre) = self.output_slice(output);
        let fill = fill * (h / self.primary_size().1.max(1.0)) as f32;
        let translation = self.wgpu_state.fit_placement(height, fill, centre, pose);
        let rotation = pose.rotation();

        let mut snapshot = self
            .world
            .get::<&Transform>(entity)
            .map(|t| AnimSnapshot::of(&t))
            .unwrap_or(AnimSnapshot {
                translation: Vector3::new(0.0, 0.0, 0.0),
                rotation,
                scale: Vector3::new(1.0, 1.0, 1.0),
                opacity: 1.0,
            });
        snapshot.translation = translation;
        snapshot.rotation = rotation;
        snapshot.scale = self.natural_scale(entity).unwrap_or(snapshot.scale);
        snapshot.opacity = 1.0;
        snapshot
    }

    pub(crate) fn tween_to(&mut self, entity: Entity, end: AnimSnapshot) {
        let Ok(start) = self.world.get::<&Transform>(entity).map(|t| AnimSnapshot::of(&t)) else {
            return;
        };
        if !self.config.animation.enabled {
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
                end.apply_to(transform);
            }
            return;
        }
        let duration = self.config.animation.present_ms;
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
            toplevel.send_close();
        }
    }

    /// Brings a window to the user: spotlit if it was out in the world, and focused.
    pub fn activate_window(&mut self, entity: Entity) {
        let entity = self.family_root(entity);
        if self.restore_window(entity) {
            return;
        }
        let raised = self
            .world
            .get::<&Presentation>(entity)
            .is_ok_and(|p| p.state != WindowState::Ambient);
        if !raised {
            self.raise_window(entity, WindowState::Spotlit);
        }
        self.focus_entity(entity);
    }

    pub(crate) fn toplevel_for(&self, entity: Entity) -> Option<ToplevelSurface> {
        let surface_id = self.world.get::<&WaylandSurface>(entity).ok()?.id.clone();
        self.toplevels
            .iter()
            .find(|t| t.wl_surface().id() == surface_id)
            .cloned()
    }

    pub(crate) fn configured_size(&self, surface: &ToplevelSurface) -> (i32, i32) {
        surface
            .current_state()
            .size
            .map(|s| (s.w, s.h))
            .unwrap_or((
                self.config.windows.default_width,
                self.config.windows.default_height,
            ))
    }

    /// A presented or spotlit window dims the world on its own output.
    pub fn tick_backdrop(&mut self, dt_ms: f32) {
        let dimming: Vec<String> = self
            .world
            .query::<(&Presentation, &WaylandSurface)>()
            .iter()
            .filter(|(_, (p, s))| matches!(p.state, WindowState::Presented | WindowState::Spotlit) && !s.closing)
            .map(|(_, (p, _))| p.output.clone())
            .collect();
        let step = if self.config.animation.enabled { dt_ms / self.config.animation.present_ms.max(1.0) } else { 1.0 };
        let names: Vec<String> = self.outputs.iter().map(|s| s.name().to_string()).collect();
        let dims = &mut self.wgpu_state.backdrop_dim;
        dims.retain(|name, _| names.contains(name));
        for name in names {
            let target = if dimming.contains(&name) { 1.0 } else { 0.0 };
            let current = dims.entry(name).or_insert(0.0);
            *current = if *current < target { (*current + step).min(target) } else { (*current - step).max(target) };
        }
    }
}

#[cfg(test)]
#[path = "../tests/state/presentation.rs"]
mod tests;
