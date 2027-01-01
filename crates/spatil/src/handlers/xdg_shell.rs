use smithay::delegate_xdg_shell;
use smithay::desktop::{
    PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy,
    find_popup_root_surface,
};
use smithay::input::pointer::Focus;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::Resource;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::utils::{Logical, Point, Serial, SERIAL_COUNTER};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::shell::xdg::{
    Configure, PopupSurface, PositionerState, ShellClient, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use spatil_world::animation::Easing;

use crate::input::resize::Edges;

use crate::state::SpatilState;
use crate::scene::animation::{self, AnimSnapshot, OnComplete};
use crate::scene::components::{
    OnGlass, Spotlight, Tethered, Transform, Transient, Unplaced, WaylandSurface,
};

/// The configure a request is owed. Before the first one, that one answers it.
pub(crate) fn answer(toplevel: &ToplevelSurface) {
    if toplevel.is_initial_configure_sent() {
        toplevel.send_configure();
    }
}

impl XdgShellHandler for SpatilState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn client_pong(&mut self, client: ShellClient) {
        self.sign_of_life(&client);
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        if let Some(output) = self.output_under_pointer() {
            crate::state::frame_callbacks::prefer_output(surface.wl_surface(), &output);
        }
        // Behind a fullscreen window it can't be seen: whether it gets the keyboard waits until it shows.
        // So does one that may be an app you picked and then left.
        let focused = !self.session_locked() && self.fullscreen_here().is_none() && !self.waiting.left_any();
        if focused {
            surface.with_pending_state(|state| {
                state.states.set(xdg_toplevel::State::Activated);
            });
        }

        self.toplevels.push(surface.clone());
        self.x11_window_opened(surface.wl_surface());

        let window_id = self.next_window_id();
        let centred = self.take_centred_window();
        // Its place waits for its first buffer, which has its real size.
        let entity = self.world.spawn((
            Transform::default(),
            WaylandSurface::new(surface.wl_surface().clone(), window_id),
            Unplaced,
        ));
        if centred {
            let _ = self.world.insert(entity, (Spotlight, Transient));
        }

        if focused
            && let Some(keyboard) = self.seat.get_keyboard()
        {
            let serial = SERIAL_COUNTER.next_serial();
            keyboard.set_focus(self, Some(surface.wl_surface().clone()), serial);
        }
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.wake("a window");
        let id_to_remove = surface.wl_surface().id();
        self.unlist_toplevel(&id_to_remove);
        self.stop_capturing(&id_to_remove);
        self.toplevels
            .retain(|t| t.wl_surface().id() != id_to_remove);
        self.x11_window_closed(surface.wl_surface());

        let mut entity_to_close = None;
        let mut closed_window_id = None;
        for (entity, wayland_surface) in self.world.query::<&WaylandSurface>().iter() {
            if wayland_surface.id == id_to_remove {
                entity_to_close = Some(entity);
                closed_window_id = Some(wayland_surface.window_id);
                break;
            }
        }

        if let Some(entity) = entity_to_close {
            let had_keyboard = self.seat.get_keyboard().and_then(|k| k.current_focus()).is_some_and(|s| s.id() == id_to_remove);
            let asked_by = self.world.get::<&Tethered>(entity).ok().map(|t| t.parent).filter(|_| had_keyboard);
            self.drop_drag_of(entity);
            self.leave_glass(entity);
            self.villages.close(entity);
            self.picked_closed(entity);
            self.release_dialogs_of(entity);
            self.drop_resize_of(entity);
            self.despawn_popups_of(entity);
            if self.config.animation.enabled {
                // The entity outlives its destroyed Wayland surface to play the
                // exit animation so the despawn + texture release happen when it ends.
                let mode = self.config.scene_graph.scene_mode();
                let close_ms = self.config.animation.close_ms;
                if let Ok(surface) = self.world.query_one_mut::<&mut WaylandSurface>(entity) {
                    surface.closing = true;
                }
                if let Some(resting) = self
                    .world
                    .get::<&Transform>(entity)
                    .ok()
                    .map(|t| AnimSnapshot::of(&t))
                {
                    let end = match self.config.reduced_motion() {
                        true => resting.unseen(),
                        false => animation::close_end(mode, &resting),
                    };
                    animation::tween_entity(
                        &mut self.world,
                        entity,
                        resting,
                        end,
                        close_ms,
                        Easing::EaseInOutCubic,
                        OnComplete::Despawn,
                    );
                }
            } else {
                let _ = self.world.despawn(entity);
                self.wgpu_state.remove_texture(&id_to_remove);
            }
            // A dialog gives the keyboard back to its window.
            if let Some(window) = asked_by {
                self.focus_entity(window);
            }
        }

        self.look_at_closing();

        // Let scripts react to the window going away.
        if let Some(window_id) = closed_window_id {
            self.broadcast_event(&spatil_ipc::SpatilEvent::new("window_closed", window_id));
        }
    }

    // Clients fullscreen themselves, so this path must work without our keybinding.
    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        self.wake("a window");
        match self.entity_for_surface(&surface.wl_surface().id()) {
            // A tethered dialog's place is in front of its window.
            Some(entity) if self.is_dialog(entity) => {
                answer(&surface);
            }
            Some(entity) => {
                let named = output.as_ref().and_then(Output::from_resource).map(|o| o.name());
                if self.would_cover_unasked(entity, named.clone()) {
                    answer(&surface);
                    return;
                }
                self.go_fullscreen(entity, named);
            }
            // No scene entity yet: the client is still owed a configure or it hangs.
            None => {
                answer(&surface);
            }
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.wake("a window");
        match self.entity_for_surface(&surface.wl_surface().id()) {
            Some(entity) => self.return_to_ambient(entity),
            None => {
                answer(&surface);
            }
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: WlSeat, serial: Serial) {
        self.wake("a window");
        if self.session_locked() || self.world_is_modal() {
            return;
        }
        let Some(entity) = self.entity_for_surface(&surface.wl_surface().id()) else {
            return;
        };
        if let Some(start) = self.client_grab_start(&surface, serial) {
            if self.begin_client_move(entity, self.pointer_location) {
                self.install_window_grab(start, serial);
            }
        } else if let Some(start) = self.client_touch_grab_start(&surface, serial) {
            if self.begin_client_move(entity, self.touch_grab_point(&start)) {
                self.install_window_touch_grab(start, serial);
            }
        } else {
            tracing::debug!(surface = ?surface.wl_surface().id(), "ignoring a move without a matching pointer or touch grab");
        }
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _seat: WlSeat,
        serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        self.wake("a window");
        if self.session_locked() || self.world_is_modal() {
            return;
        }
        let Some(edges) = Edges::from_xdg(edges) else {
            return;
        };
        let Some(entity) = self.entity_for_surface(&surface.wl_surface().id()) else {
            return;
        };
        if let Some(start) = self.client_grab_start(&surface, serial) {
            if self.begin_client_resize(&surface, entity, edges, self.pointer_location) {
                self.install_window_grab(start, serial);
            }
        } else if let Some(start) = self.client_touch_grab_start(&surface, serial) {
            if self.begin_client_resize(&surface, entity, edges, self.touch_grab_point(&start)) {
                self.install_window_touch_grab(start, serial);
            }
        } else {
            tracing::debug!(surface = ?surface.wl_surface().id(), "ignoring a resize without a matching pointer or touch grab");
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.wake("a window");
        match self.entity_for_surface(&surface.wl_surface().id()) {
            Some(entity) if self.is_dialog(entity) => {
                answer(&surface);
            }
            Some(entity) => self.maximize_window(entity),
            None => {
                answer(&surface);
            }
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.wake("a window");
        match self.entity_for_surface(&surface.wl_surface().id()) {
            Some(entity) => self.unmaximize_window(entity),
            None => {
                answer(&surface);
            }
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        self.wake("a window");
        if let Some(entity) = self.entity_for_surface(&surface.wl_surface().id()) {
            self.send_back(entity);
        }
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        self.wake("a window");
        self.relist_toplevel(&surface);
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.wake("a window");
        self.wgpu_state.remove_back(&surface.wl_surface().id());
        self.relist_toplevel(&surface);
    }

    fn parent_changed(&mut self, surface: ToplevelSurface) {
        self.wake("a window");
        self.tether_to_parent(&surface);
    }

    fn ack_configure(&mut self, surface: WlSurface, configure: Configure) {
        self.wake("a window");
        if let Configure::Toplevel(configure) = configure {
            self.resize_acked(&surface, configure.serial);
            self.line_acked(&surface, configure.serial);
        }
    }

    fn show_window_menu(
        &mut self,
        surface: ToplevelSurface,
        _seat: WlSeat,
        _serial: Serial,
        location: Point<i32, Logical>,
    ) {
        self.wake("a window");
        tracing::debug!(surface = ?surface.wl_surface().id(), ?location, "show_window_menu: there is no window menu");
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        self.wake("an app's menu");
        let popup = PopupKind::Xdg(surface.clone());
        if let Err(err) = self.popups.track_popup(popup.clone()) {
            tracing::warn!("failed to track popup: {err}");
            return;
        }
        if let Err(err) = surface.send_configure() {
            tracing::warn!("failed to configure popup: {err:?}");
            return;
        }
        self.spawn_popup(&popup);
    }

    fn grab(&mut self, surface: PopupSurface, _seat: WlSeat, serial: Serial) {
        self.wake("an app's menu");
        let popup = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&popup) else {
            return;
        };

        let focused = self
            .seat
            .get_keyboard()
            .and_then(|keyboard| keyboard.current_focus());
        if focused.map(|surface| self.root_surface(&surface)).as_ref() != Some(&root) {
            let _ = PopupManager::dismiss_popup(&root, &popup);
            return;
        }

        let Ok(mut grab) = self.popups.grab_popup(root, popup, &self.seat, serial) else {
            return;
        };
        let (Some(keyboard), Some(pointer)) = (self.seat.get_keyboard(), self.seat.get_pointer())
        else {
            return;
        };

        let nests = |grabbed: bool, has: &dyn Fn(Serial) -> bool| {
            !grabbed || has(serial) || grab.previous_serial().is_none_or(has)
        };
        if !nests(keyboard.is_grabbed(), &|s| keyboard.has_grab(s))
            || !nests(pointer.is_grabbed(), &|s| pointer.has_grab(s))
        {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }

        keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        self.wake("an app's menu");
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        self.wake("an app's menu");
        self.despawn_popup(&surface.wl_surface().id());
    }
}

impl SpatilState {
    /// The first configure: the size it will have where it opens, so it draws itself once.
    pub(crate) fn begin_toplevel(&mut self, toplevel: &ToplevelSurface) {
        self.wake("a window");
        let Some(entity) = self.entity_for_surface(&toplevel.wl_surface().id()) else { return };
        let centred = self.world.satisfies::<&Spotlight>(entity).unwrap_or(false);
        if self.is_dialog(entity) {
            toplevel.with_pending_state(|state| state.size = None);
        } else if !centred && !self.session_locked() && self.may_be_moved() && self.fullscreen_here().is_none_or(|over| self.asked_for(entity, over)) {
            let output = self.glass_here();
            let tile = self.glass_area(&output);
            self.fill(toplevel, &OnGlass { output, tile }, true);
        } else {
            let size = (self.config.windows.default_width, self.config.windows.default_height);
            toplevel.with_pending_state(|state| state.size = Some(size.into()));
        }
        toplevel.send_configure();
    }
}

delegate_xdg_shell!(SpatilState);
