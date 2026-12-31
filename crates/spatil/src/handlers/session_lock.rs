use smithay::delegate_session_lock;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::wayland::session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker};

use crate::state::SpatilState;

impl SessionLockHandler for SpatilState {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        self.wake("the lock");
        self.begin_lock(confirmation);
    }

    fn unlock(&mut self) {
        self.wake("the lock");
        self.request_unlock();
    }

    // smithay sends the initial configure right after this returns, and only if a size was set.
    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        self.wake("the lock");
        if let Some(output) = smithay::output::Output::from_resource(&output) {
            crate::state::frame_callbacks::prefer_output(surface.wl_surface(), &output);
        }
        self.add_lock_surface(surface, output);
    }
}

delegate_session_lock!(SpatilState);
