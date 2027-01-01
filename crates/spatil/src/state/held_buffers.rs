use std::sync::Mutex;

use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{
    BufferAssignment, SurfaceAttributes, SurfaceData, TraversalAction, with_states, with_surface_tree_downward,
};
use smithay::wayland::dmabuf::get_dmabuf;

use crate::state::SpatilState;

/// Smithay disconnects a locker whose lock surface has no current buffer.
const LOCK_SURFACE_ROLE: &str = "ext_session_lock_surface_v1";

/// A surface's dmabuf, taken from Smithay so that Spatil decides when it is released.
#[derive(Default)]
struct Held(Mutex<Option<WlBuffer>>);

fn held(states: &SurfaceData) -> &Held {
    states.data_map.insert_if_missing_threadsafe(Held::default);
    states.data_map.get::<Held>().unwrap()
}

/// The buffer the surface shows, whoever keeps it.
pub fn attached_buffer(states: &SurfaceData) -> Option<WlBuffer> {
    match &states.cached_state.get::<SurfaceAttributes>().current().buffer {
        Some(BufferAssignment::NewBuffer(buffer)) => Some(buffer.clone()),
        Some(BufferAssignment::Removed) => None,
        None => states.data_map.get::<Held>().and_then(|held| held.0.lock().unwrap().clone()),
    }
}

/// Takes a newly current dmabuf; returns it and the buffer it replaced.
fn take_current(states: &SurfaceData) -> (Option<WlBuffer>, Option<WlBuffer>) {
    if states.role == Some(LOCK_SURFACE_ROLE) {
        return (None, None);
    }
    let mut attributes = states.cached_state.get::<SurfaceAttributes>();
    let current = attributes.current();
    let taken = match &current.buffer {
        None => return (None, None),
        Some(BufferAssignment::NewBuffer(buffer)) if get_dmabuf(buffer).is_ok() => Some(buffer.clone()),
        Some(_) => None,
    };
    if taken.is_some() {
        current.buffer = None;
    }
    let old = std::mem::replace(&mut *held(states).0.lock().unwrap(), taken.clone());
    let replaced = old.filter(|old| Some(old) != taken.as_ref());
    (taken, replaced)
}

impl SpatilState {
    /// After a commit: takes over the dmabufs that became current in `surface`'s tree, so a
    /// replaced one is released only once the GPU has stopped reading it.
    pub fn hold_committed_buffers(&mut self, surface: &WlSurface) {
        let mut changes = Vec::new();
        with_surface_tree_downward(
            surface,
            (),
            |_, _, _| TraversalAction::DoChildren(()),
            |_, states, _| changes.push(take_current(states)),
            |_, _, _| true,
        );
        for (taken, replaced) in changes {
            if let Some(taken) = taken {
                self.scanout_fences.in_flight.reclaim(&taken);
                self.owe_no_longer(&taken);
            }
            if let Some(replaced) = replaced {
                self.release_when_unread(replaced);
            }
        }
    }

    pub fn drop_held_buffer(&mut self, surface: &WlSurface) {
        let buffer = with_states(surface, |states| {
            states.data_map.get::<Held>().and_then(|held| held.0.lock().unwrap().take())
        });
        if let Some(buffer) = buffer {
            self.release_when_unread(buffer);
        }
    }

    /// Once no screen shows it and no frame that is being drawn reads it.
    pub(super) fn release_when_unread(&mut self, buffer: WlBuffer) {
        if self.owe(&buffer) {
            return;
        }
        if let Some(buffer) = self.scanout_fences.in_flight.hold(buffer) {
            buffer.release();
        }
    }
}
