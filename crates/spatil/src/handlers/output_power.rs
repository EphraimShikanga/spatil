//! zwlr_output_power_management_v1: clients turning the screen off and on.

use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::output_power_management::v1::server::{
    zwlr_output_power_manager_v1::{self, ZwlrOutputPowerManagerV1},
    zwlr_output_power_v1::{self, Mode, ZwlrOutputPowerV1},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};

use crate::familiar::output_power::PowerCause;
use crate::state::SpatilState;

/// Every live `zwlr_output_power_v1`, with the name of the output it controls.
#[derive(Default)]
pub struct OutputPowerManagerState {
    powers: Vec<(ZwlrOutputPowerV1, String)>,
}

impl OutputPowerManagerState {
    pub fn new(display_handle: &DisplayHandle) -> Self {
        display_handle.create_global::<SpatilState, ZwlrOutputPowerManagerV1, ()>(1, ());
        Self::default()
    }
}

fn mode(on: bool) -> Mode {
    if on { Mode::On } else { Mode::Off }
}

impl SpatilState {
    fn output_on(&self, name: &str) -> Option<bool> {
        if self.output_power.is_empty() {
            return (self.output.name() == name).then_some(true);
        }
        self.output_power.iter().find(|o| o.name == name).map(|o| o.on)
    }

    /// Tells every protocol object its output's power, after a change; `failed` once its
    /// output is gone.
    pub fn send_output_power_modes(&mut self) {
        let powers = std::mem::take(&mut self.output_power_state.powers);
        for (power, name) in powers {
            match self.output_on(&name) {
                Some(on) => {
                    power.mode(mode(on));
                    self.output_power_state.powers.push((power, name));
                }
                None => power.failed(),
            }
        }
    }
}

impl GlobalDispatch<ZwlrOutputPowerManagerV1, ()> for SpatilState {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrOutputPowerManagerV1>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwlrOutputPowerManagerV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &ZwlrOutputPowerManagerV1,
        request: zwlr_output_power_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwlr_output_power_manager_v1::Request::GetOutputPower { id, output } = request {
            let power = data_init.init(id, ());
            let name = Output::from_resource(&output).map(|o| o.name());
            match name.and_then(|n| state.output_on(&n).map(|on| (n, on))) {
                Some((name, on)) => {
                    power.mode(mode(on));
                    state.output_power_state.powers.push((power, name));
                }
                None => power.failed(),
            }
        }
    }
}

impl Dispatch<ZwlrOutputPowerV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        power: &ZwlrOutputPowerV1,
        request: zwlr_output_power_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let zwlr_output_power_v1::Request::SetMode { mode: wanted } = request else {
            return;
        };
        if !state.output_power_state.powers.iter().any(|(p, _)| p == power) {
            return;
        }
        match wanted {
            WEnum::Value(Mode::On) => state.set_output_power(true, PowerCause::Protocol),
            WEnum::Value(Mode::Off) if state.session_locked() && !state.screen_off() => {
                tracing::info!("output power: a client asked for the screen off while locked; refused");
                power.mode(Mode::On);
            }
            WEnum::Value(Mode::Off) => state.set_output_power(false, PowerCause::Protocol),
            _ => power.post_error(zwlr_output_power_v1::Error::InvalidMode, "no such power mode"),
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, power: &ZwlrOutputPowerV1, _data: &()) {
        state.output_power_state.powers.retain(|(p, _)| p != power);
    }
}
