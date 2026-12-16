use std::sync::Arc;

use futures_util::stream::StreamExt;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, Sender, channel};
use zbus::message::Type as MessageType;
use zbus::{Connection, MatchRule, MessageStream, proxy};

use crate::familiar::icon_source;
use crate::familiar::module::{ModuleId, ModuleState};
use crate::services::power_profiles::{self, Charge, PowerEvent, PowerRequest, Profiles};
use crate::state::SpatilState;

const SERVICE: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const LOW: f64 = 15.0;

/// What the Power panel reads beyond the overview's `control::Battery`.
#[derive(Debug, Clone, PartialEq)]
pub struct PowerLive {
    pub charge: Charge,
    pub seconds: i64,
    pub health: Option<f64>,
    pub profiles: Profiles,
}

impl Default for PowerLive {
    fn default() -> Self {
        Self { charge: Charge::Unknown, seconds: 0, health: None, profiles: Profiles::Absent }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BatteryStatus {
    pub present: bool,
    pub percentage: f64,
    pub charge: Charge,
    pub charging: bool,
    pub full: bool,
    pub upower_icon: String,
    /// Seconds to empty, or to full while charging; zero when UPower does not know.
    pub seconds: i64,
}

impl BatteryStatus {
    pub fn absent() -> Self {
        Self {
            present: false,
            percentage: 0.0,
            charge: Charge::Unknown,
            charging: false,
            full: false,
            upower_icon: String::new(),
            seconds: 0,
        }
    }

    /// What the control centre's Battery tile reads.
    pub fn reading(&self) -> crate::familiar::control::Battery {
        crate::familiar::control::Battery {
            percent: self.percentage.round().clamp(0.0, 100.0) as u8,
            seconds: (self.seconds > 0).then_some(self.seconds as u64),
        }
    }

    pub fn icon_name(&self) -> String {
        if !self.upower_icon.is_empty() && self.upower_icon != "battery-missing-symbolic" {
            return self.upower_icon.clone();
        }
        let step = ((self.percentage / 10.0).round() as i64 * 10).clamp(0, 100);
        match (self.charging, step) {
            (true, 100) => "battery-full-charged-symbolic".to_string(),
            (true, _) => format!("battery-level-{step}-charging-symbolic"),
            (false, 100) => "battery-full-symbolic".to_string(),
            (false, _) => format!("battery-level-{step}-symbolic"),
        }
    }

    pub fn level(&self) -> Option<f32> {
        self.present.then(|| (self.percentage / 100.0).clamp(0.0, 1.0) as f32)
    }

    pub fn urgent(&self) -> bool {
        self.present && !self.charging && !self.full && self.percentage <= LOW
    }

    pub fn detail(&self) -> String {
        if !self.present {
            return "No battery".to_string();
        }
        let percent = self.percentage.round() as i64;
        if self.full {
            format!("{percent}% · Full")
        } else if self.charging {
            format!("{percent}% · Charging")
        } else {
            format!("{percent}%")
        }
    }

    pub fn summary(&self) -> String {
        if !self.present {
            return "No battery".to_string();
        }
        let percent = self.percentage.round() as i64;
        if self.full {
            format!("Battery {percent}% (full)")
        } else if self.charging {
            format!("Battery {percent}% (charging)")
        } else {
            format!("Battery {percent}%")
        }
    }
}

#[proxy(
    interface = "org.freedesktop.UPower.Device",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower/devices/DisplayDevice"
)]
trait Device {
    #[zbus(property)]
    fn is_present(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn icon_name(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn time_to_empty(&self) -> zbus::Result<i64>;
    #[zbus(property)]
    fn time_to_full(&self) -> zbus::Result<i64>;
}

async fn read_status(connection: &Connection) -> BatteryStatus {
    let Ok(device) = DeviceProxy::new(connection).await else {
        return BatteryStatus::absent();
    };
    let present = device.is_present().await.unwrap_or(false);
    if !present {
        return BatteryStatus::absent();
    }
    let state = device.state().await.unwrap_or(0);
    let charging = matches!(state, 1 | 5);
    let seconds = if charging { device.time_to_full().await } else { device.time_to_empty().await }.unwrap_or(0);
    BatteryStatus {
        seconds,
        present,
        percentage: device.percentage().await.unwrap_or(0.0),
        charge: Charge::from_upower(state),
        charging: matches!(state, 1 | 5),
        full: state == 4,
        upower_icon: device.icon_name().await.unwrap_or_default(),
    }
}

/// The DisplayDevice reading; None when there is no battery.
type Reading = Option<(ModuleState, crate::familiar::control::Battery, Charge, i64)>;

/// Starts the UPower and power-profiles workers; returns the profile request sender.
pub fn init_power(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<std::sync::mpsc::Sender<PowerRequest>> {
    let (tx, rx) = channel::<Reading>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(reading) = event {
            match reading {
                Some((module, status, charge, seconds)) => {
                    state.battery = Some(module);
                    state.battery_status = Some(status);
                    state.power.charge = charge;
                    state.power.seconds = seconds;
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
    if let Err(err) = std::thread::Builder::new()
        .name("spatil-power".into())
        .spawn(move || run(tx))
    {
        tracing::warn!("could not start the battery thread: {err}");
    }

    let (tx, rx) = channel::<PowerEvent>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(event) = event {
            match event {
                PowerEvent::Profiles(profiles) => state.power.profiles = profiles,
                PowerEvent::Health(health) => state.power.health = health,
            }
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the power profiles event source: {err}");
        return None;
    }
    power_profiles::spawn(tx)
}

fn run(tx: Sender<Reading>) {
    pollster::block_on(async move {
        let Ok(connection) = Connection::system().await else {
            tracing::info!("no system bus; the battery module is unavailable");
            return;
        };

        let mut last: Option<BatteryStatus> = None;
        publish(&connection, &tx, &mut last).await;

        let rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(SERVICE)
            .and_then(|b| b.path(DISPLAY_DEVICE))
            .map(|b| b.build());
        let Ok(rule) = rule else { return };
        let Ok(mut changes) = MessageStream::for_match_rule(rule, &connection, Some(1024)).await else {
            tracing::warn!("cannot watch UPower; battery will not update");
            return;
        };
        while changes.next().await.is_some() {
            publish(&connection, &tx, &mut last).await;
        }
    });
}

async fn publish(connection: &Connection, tx: &Sender<Reading>, last: &mut Option<BatteryStatus>) {
    let status = read_status(connection).await;
    if last.as_ref() == Some(&status) {
        return;
    }
    if !status.present {
        let _ = tx.send(None);
        *last = Some(status);
        return;
    }
    tracing::info!("power: {}", status.summary());

    let mut module = ModuleState::new(ModuleId::Battery);
    let name = status.icon_name();
    module.icon = icon_source(&name)
        .or_else(|| icon_source("battery-full-symbolic"))
        .map(Arc::new);
    module.level = status.level();
    module.active = !status.urgent();
    module.urgent = status.urgent();
    module.label = status.summary();
    module.tooltip = status.summary();
    module.title = "Battery".to_string();
    module.detail = status.detail();
    let _ = tx.send(Some((module, status.reading(), status.charge, status.seconds)));
    *last = Some(status);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percentage: f64, charging: bool) -> BatteryStatus {
        BatteryStatus {
            present: true,
            percentage,
            charge: if charging { Charge::Charging } else { Charge::Discharging },
            charging,
            full: false,
            upower_icon: String::new(),
            seconds: 0,
        }
    }

    #[test]
    fn upower_names_the_icon_when_it_offers_one() {
        let mut status = battery(63.0, false);
        status.upower_icon = "battery-level-60-symbolic".to_string();
        assert_eq!(status.icon_name(), "battery-level-60-symbolic");
    }

    #[test]
    fn without_upowers_name_the_level_is_rounded_to_a_stock_icon() {
        assert_eq!(battery(63.0, false).icon_name(), "battery-level-60-symbolic");
        assert_eq!(battery(97.0, false).icon_name(), "battery-full-symbolic");
        assert_eq!(battery(63.0, true).icon_name(), "battery-level-60-charging-symbolic");
        assert_eq!(battery(0.0, false).icon_name(), "battery-level-0-symbolic");
    }

    #[test]
    fn only_a_draining_battery_is_urgent() {
        assert!(battery(9.0, false).urgent());
        assert!(!battery(9.0, true).urgent(), "charging is not an emergency");
        assert!(!battery(80.0, false).urgent());
        assert!(!BatteryStatus::absent().urgent());
    }

    #[test]
    fn a_desktop_without_a_battery_reports_no_level() {
        assert_eq!(BatteryStatus::absent().level(), None);
        assert_eq!(BatteryStatus::absent().summary(), "No battery");
        assert_eq!(battery(50.0, false).level(), Some(0.5));
    }

    #[test]
    fn the_summary_distinguishes_charging_from_full() {
        assert_eq!(battery(63.0, false).summary(), "Battery 63%");
        assert_eq!(battery(63.0, true).summary(), "Battery 63% (charging)");
        let full = BatteryStatus { full: true, ..battery(100.0, true) };
        assert_eq!(full.summary(), "Battery 100% (full)");
    }
}
