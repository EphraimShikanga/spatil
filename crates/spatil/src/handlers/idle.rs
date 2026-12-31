use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::idle_inhibit::IdleInhibitHandler;
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
use smithay::{delegate_idle_inhibit, delegate_idle_notify};

use crate::state::SpatilState;

impl IdleNotifierHandler for SpatilState {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.idle_notifier_state
    }
}

delegate_idle_notify!(SpatilState);

// Whether one counts is decided every frame (`tick_idle_holds`), not here.
impl IdleInhibitHandler for SpatilState {
    fn inhibit(&mut self, surface: WlSurface) {
        self.wake("what keeps the screen on");
        self.add_idle_inhibitor(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.wake("what keeps the screen on");
        self.remove_idle_inhibitor(&surface);
    }
}

delegate_idle_inhibit!(SpatilState);
