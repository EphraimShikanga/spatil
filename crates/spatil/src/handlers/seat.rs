use smithay::wayland::tablet_manager::TabletSeatHandler;
use smithay::delegate_cursor_shape;
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_keyboard::WlKeyboard;
use smithay::reexports::wayland_server::protocol::wl_pointer::WlPointer;
use smithay::reexports::wayland_server::protocol::wl_seat::{self, WlSeat};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::protocol::wl_touch::WlTouch;
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, Resource, delegate_dispatch, delegate_global_dispatch};

use smithay::wayland::selection::data_device::set_data_device_focus;
use smithay::wayland::selection::primary_selection::set_primary_focus;
use smithay::wayland::seat::{KeyboardUserData, PointerUserData, SeatGlobalData, SeatUserData, TouchUserData};

use crate::state::SpatilState;

impl SeatHandler for SpatilState {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<SpatilState> {
        &mut self.seat_state
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.cursor.client = image;
        self.redraw.pointer = true;
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        self.wake("the focus");
        let focused = focused.map(|surface| self.root_surface(surface));
        self.wgpu_state.focused_surface = focused.as_ref().map(|s| s.id());
        self.escape_focus_moved(self.wgpu_state.focused_surface.clone().as_ref());
        self.note_focus_for_switching(focused.as_ref());
        self.refresh_shortcuts_inhibitors();

        let client = focused.as_ref().and_then(|surface| {
            self.display_handle.get_client(surface.id()).ok()
        });
        set_data_device_focus(&self.display_handle.clone(), seat, client.clone());
        set_primary_focus(&self.display_handle.clone(), seat, client);

        for toplevel in &self.toplevels {
            let is_focused = focused.as_ref() == Some(toplevel.wl_surface());
            toplevel.with_pending_state(|state| {
                if is_focused {
                    state.states.set(xdg_toplevel::State::Activated);
                } else {
                    state.states.unset(xdg_toplevel::State::Activated);
                }
            });
            if toplevel.is_initial_configure_sent() {
                toplevel.send_pending_configure();
            }
        }
    }
}

// `delegate_seat!`, but for the requests on the seat itself.
delegate_global_dispatch!(SpatilState: [WlSeat: SeatGlobalData<SpatilState>] => SeatState<SpatilState>);
delegate_dispatch!(SpatilState: [WlPointer: PointerUserData<SpatilState>] => SeatState<SpatilState>);
delegate_dispatch!(SpatilState: [WlKeyboard: KeyboardUserData<SpatilState>] => SeatState<SpatilState>);
delegate_dispatch!(SpatilState: [WlTouch: TouchUserData<SpatilState>] => SeatState<SpatilState>);

impl Dispatch<WlSeat, SeatUserData<Self>> for SpatilState {
    fn request(
        state: &mut Self,
        client: &Client,
        seat: &WlSeat,
        request: wl_seat::Request,
        data: &SeatUserData<Self>,
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        state.with_kept_keys_up(|state| {
            <SeatState<Self> as Dispatch<WlSeat, SeatUserData<Self>, Self>>::request(state, client, seat, request, data, dh, init);
        });
    }

    fn destroyed(state: &mut Self, client: ClientId, seat: &WlSeat, data: &SeatUserData<Self>) {
        <SeatState<Self> as Dispatch<WlSeat, SeatUserData<Self>, Self>>::destroyed(state, client, seat, data);
    }
}

// cursor_shape's dispatch requires it; there are no tablets yet.
impl TabletSeatHandler for SpatilState {}

delegate_cursor_shape!(SpatilState);
