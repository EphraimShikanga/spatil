use calloop::channel::Sender;
use futures_util::stream::StreamExt;
use zbus::message::Type as MessageType;
use zbus::{Connection, MatchRule, MessageStream, proxy};

use super::power_profiles::Charge;
use super::tray::TrayPixmap;
use super::tray::icon::icon_source;

const SERVICE: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const LOW: f64 = 15.0;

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

/// The DisplayDevice reading and its theme icon, decoded on the worker; None when there is no battery.
pub type BatteryUpdate = Option<(BatteryStatus, Option<TrayPixmap>)>;

pub fn spawn(events: Sender<BatteryUpdate>) {
    if let Err(err) = std::thread::Builder::new()
        .name("spatil-power".into())
        .spawn(move || run(events))
    {
        tracing::warn!("could not start the battery thread: {err}");
    }
}

fn run(tx: Sender<BatteryUpdate>) {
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
        let Ok(changes) = MessageStream::for_match_rule(rule, &connection, Some(1024)).await else {
            tracing::warn!("cannot watch UPower; battery will not update");
            return;
        };
        // The battery may have drained while asleep, with no signal from UPower on waking.
        let resumes = match sleep_rule() {
            Some(rule) => MessageStream::for_match_rule(rule, &connection, Some(16)).await.ok(),
            None => None,
        };
        let resumed = futures_util::stream::iter(resumes)
            .flatten()
            .map(|m| m.ok().and_then(|m| m.body().deserialize::<bool>().ok()) == Some(false));
        let mut reads = futures_util::stream::select(changes.map(|_| true), resumed);
        while let Some(read) = reads.next().await {
            if read {
                publish(&connection, &tx, &mut last).await;
            }
        }
    });
}

fn sleep_rule() -> Option<MatchRule<'static>> {
    MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.login1")
        .and_then(|b| b.path("/org/freedesktop/login1"))
        .and_then(|b| b.interface("org.freedesktop.login1.Manager"))
        .and_then(|b| b.member("PrepareForSleep"))
        .map(|b| b.build())
        .ok()
}

async fn publish(connection: &Connection, tx: &Sender<BatteryUpdate>, last: &mut Option<BatteryStatus>) {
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

    let icon = icon_source(&status.icon_name()).or_else(|| icon_source("battery-full-symbolic"));
    let _ = tx.send(Some((status.clone(), icon)));
    *last = Some(status);
}

#[cfg(test)]
#[path = "tests/power.rs"]
mod tests;
