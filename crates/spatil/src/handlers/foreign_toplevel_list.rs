//! ext_foreign_toplevel_list_v1: every mapped toplevel, for external window lists.

use smithay::delegate_foreign_toplevel_list;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::with_states;
use smithay::wayland::foreign_toplevel_list::{ForeignToplevelListHandler, ForeignToplevelListState};
use smithay::wayland::shell::xdg::{ToplevelSurface, XdgToplevelSurfaceData};

use crate::state::SpatilState;

pub(crate) fn title_and_app_id(surface: &WlSurface) -> (String, String) {
    with_states(surface, |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .and_then(|data| data.lock().ok())
            .map(|role| (role.title.clone().unwrap_or_default(), role.app_id.clone().unwrap_or_default()))
            .unwrap_or_default()
    })
}

/// Lists are read line by line, so a title stays on its own.
fn on_one_line(title: String) -> String {
    title.replace(char::is_control, " ")
}

impl SpatilState {
    /// Listed once it is mapped (its first buffer), so lists never show a window not yet drawn.
    pub fn list_toplevel(&mut self, surface_id: &ObjectId) {
        if self.foreign_toplevels.contains_key(surface_id) {
            return;
        }
        let Some(toplevel) = self.toplevels.iter().find(|t| &t.wl_surface().id() == surface_id).cloned() else {
            return;
        };
        let (title, app_id) = title_and_app_id(toplevel.wl_surface());
        let handle = self.foreign_toplevel_list_state.new_toplevel::<Self>(on_one_line(title), app_id);
        self.foreign_toplevels.insert(surface_id.clone(), handle);
    }

    pub fn relist_toplevel(&mut self, toplevel: &ToplevelSurface) {
        let Some(handle) = self.foreign_toplevels.get(&toplevel.wl_surface().id()) else {
            return;
        };
        let (title, app_id) = title_and_app_id(toplevel.wl_surface());
        handle.send_title(&on_one_line(title));
        handle.send_app_id(&app_id);
        handle.send_done();
    }

    pub fn unlist_toplevel(&mut self, surface_id: &ObjectId) {
        if let Some(handle) = self.foreign_toplevels.remove(surface_id) {
            self.foreign_toplevel_list_state.remove_toplevel(&handle);
        }
    }
}

impl ForeignToplevelListHandler for SpatilState {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.foreign_toplevel_list_state
    }
}

delegate_foreign_toplevel_list!(SpatilState);
