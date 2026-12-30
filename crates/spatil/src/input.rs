pub mod borrow;
pub mod carry_village;
pub mod constraints;
pub mod contact;
pub mod devices;
pub mod gestures;
pub mod drag;
pub mod input_method;
pub mod name_handle;
pub mod keyboard;
mod libinput;
mod pointer;
pub mod raycast;
mod reach;
pub mod resize;
pub mod shortcuts_inhibit;
mod switches;
pub mod tap;
pub mod tile_line;
pub mod touch;
pub mod travel;
pub mod wake;
pub mod window_grab;
pub mod xkb;

use crate::state::SpatilState;

impl SpatilState {
    /// Milliseconds since compositor start, for input event timestamps.
    pub(crate) fn input_time(&self) -> u32 {
        self.start_time.elapsed().as_millis() as u32
    }
}
