use smithay::{delegate_data_device, delegate_primary_selection};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::primary_selection::{PrimarySelectionHandler, PrimarySelectionState};

use crate::state::SpatilState;

impl SelectionHandler for SpatilState {
    type SelectionUserData = ();
}

impl ClientDndGrabHandler for SpatilState {}

impl ServerDndGrabHandler for SpatilState {}

impl DataDeviceHandler for SpatilState {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl PrimarySelectionHandler for SpatilState {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}

delegate_data_device!(SpatilState);
delegate_primary_selection!(SpatilState);
