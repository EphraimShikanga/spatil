//! xdg_foreign v2 and xdg_wm_dialog_v1: both feed the dialog tether.

use smithay::wayland::shell::xdg::ToplevelSurface;
use smithay::wayland::shell::xdg::dialog::XdgDialogHandler;
use smithay::wayland::xdg_foreign::{XdgForeignHandler, XdgForeignState};
use smithay::{delegate_xdg_dialog, delegate_xdg_foreign};

use crate::state::SpatilState;

impl XdgForeignHandler for SpatilState {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.xdg_foreign_state
    }
}

impl XdgDialogHandler for SpatilState {
    fn modal_changed(&mut self, toplevel: ToplevelSurface, is_modal: bool) {
        self.wake("a dialog");
        self.set_dialog_modal(&toplevel, is_modal);
    }
}

delegate_xdg_foreign!(SpatilState);
delegate_xdg_dialog!(SpatilState);
