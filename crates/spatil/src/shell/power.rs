use std::sync::Arc;

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::power::{self, BatteryStatus, BatteryUpdate};
use spatil_services::power_profiles::{self, Charge, PowerEvent, PowerRequest, Profiles, WhenEmpty};
use spatil_shell::low_battery::{Reading, Supply};
use spatil_services::tray::TrayPixmap;

use crate::shell::control::Battery;
use crate::shell::module::{ModuleId, ModuleState};
use crate::state::SpatilState;

/// What the Power panel reads beyond the overview's `control::Battery`.
#[derive(Debug, Clone, PartialEq)]
pub struct PowerLive {
    pub charge: Charge,
    pub seconds: i64,
    pub health: Option<f64>,
    pub profiles: Profiles,
    pub when_empty: Option<WhenEmpty>,
}

impl Default for PowerLive {
    fn default() -> Self {
        Self { charge: Charge::Unknown, seconds: 0, health: None, profiles: Profiles::Absent, when_empty: None }
    }
}

/// Starts the UPower and power-profiles workers; returns the profile request sender.
pub fn init_power(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<std::sync::mpsc::Sender<PowerRequest>> {
    let (tx, rx) = channel::<BatteryUpdate>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        state.wake("the battery");
        if let Event::Msg(update) = event {
            match update {
                Some((status, icon)) => {
                    state.battery = Some(module(&status, icon));
                    state.battery_status = Some(reading(&status));
                    state.power.charge = status.charge;
                    state.power.seconds = status.seconds;
                }
                None => {
                    state.battery = None;
                    state.battery_status = None;
                }
            }
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the battery event source: {err}");
        return None;
    }
    power::spawn(tx);

    let (tx, rx) = channel::<PowerEvent>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        state.wake("the battery");
        if let Event::Msg(event) = event {
            match event {
                PowerEvent::Profiles(profiles) => state.power.profiles = profiles,
                PowerEvent::Health(health) => state.power.health = health,
                PowerEvent::WhenEmpty(does) => state.power.when_empty = does,
            }
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the power profiles event source: {err}");
        return None;
    }
    power_profiles::spawn(tx)
}

/// What the control centre's Battery tile reads.
fn reading(status: &BatteryStatus) -> Battery {
    Battery {
        percent: status.percentage.round().clamp(0.0, 100.0) as u8,
        seconds: (status.seconds > 0).then_some(status.seconds as u64),
    }
}

impl SpatilState {
    /// What the two warnings go by: the same number as everyone is shown.
    pub(crate) fn battery_reading(&self) -> Option<Reading> {
        let battery = self.battery_status.as_ref()?;
        let supply = match self.power.charge {
            Charge::Discharging => Supply::Draining,
            Charge::Charging | Charge::Full | Charge::Pending => Supply::Plugged,
            Charge::Unknown => Supply::Unsure,
        };
        Some(Reading { percent: battery.percent, seconds: battery.seconds, supply })
    }
}

fn module(status: &BatteryStatus, icon: Option<TrayPixmap>) -> ModuleState {
    let mut module = ModuleState::new(ModuleId::Battery);
    module.icon = icon.map(Arc::new);
    module.level = status.level();
    module.active = true;
    module.label = status.summary();
    module.tooltip = status.summary();
    module.title = "Battery".to_string();
    module.detail = status.detail();
    module
}
