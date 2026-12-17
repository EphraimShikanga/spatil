use calloop::channel::Sender;
use futures_util::stream::StreamExt;
use zbus::message::Type as MessageType;
use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, MatchRule, MessageStream, proxy};

use super::tray::TrayPixmap;
use super::tray::icon::icon_source;

const SERVICE: &str = "org.freedesktop.NetworkManager";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    None,
    Wired,
    Wireless,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkStatus {
    pub kind: LinkKind,
    pub connected: bool,
    pub strength: Option<u8>,
    pub name: String,
    pub wireless_enabled: bool,
}

impl NetworkStatus {
    pub fn offline() -> Self {
        Self {
            kind: LinkKind::None,
            connected: false,
            strength: None,
            name: String::new(),
            wireless_enabled: true,
        }
    }

    pub fn icon_name(&self) -> &'static str {
        if !self.connected {
            return if self.wireless_enabled {
                "network-offline-symbolic"
            } else {
                "network-wireless-disabled-symbolic"
            };
        }
        match self.kind {
            LinkKind::Wired => "network-wired-symbolic",
            LinkKind::None => "network-offline-symbolic",
            LinkKind::Wireless => match self.strength.unwrap_or(0) {
                80..=u8::MAX => "network-wireless-signal-excellent-symbolic",
                55..=79 => "network-wireless-signal-good-symbolic",
                30..=54 => "network-wireless-signal-ok-symbolic",
                5..=29 => "network-wireless-signal-weak-symbolic",
                _ => "network-wireless-signal-none-symbolic",
            },
        }
    }

    pub fn level(&self) -> Option<f32> {
        match (self.kind, self.connected) {
            (LinkKind::Wireless, true) => self.strength.map(|s| s as f32 / 100.0),
            _ => None,
        }
    }

    pub fn title(&self) -> &'static str {
        match self.kind {
            LinkKind::Wired => "Ethernet",
            LinkKind::Wireless => "Wi-Fi",
            LinkKind::None if self.wireless_enabled => "Wi-Fi",
            LinkKind::None => "Network",
        }
    }

    pub fn detail(&self) -> String {
        if !self.connected {
            return if self.wireless_enabled || self.kind == LinkKind::Wireless {
                "Not connected".to_string()
            } else {
                "Offline".to_string()
            };
        }
        match (self.kind, self.strength) {
            (LinkKind::Wireless, Some(strength)) => format!("{} · {strength}%", self.name),
            (LinkKind::Wired, _) if self.name.is_empty() => "Connected".to_string(),
            _ => self.name.clone(),
        }
    }

    pub fn summary(&self) -> String {
        if !self.connected {
            return "Offline".to_string();
        }
        match (self.kind, self.strength) {
            (LinkKind::Wireless, Some(strength)) => format!("{} ({strength}%)", self.name),
            (LinkKind::Wireless, None) => self.name.clone(),
            (LinkKind::Wired, _) => {
                if self.name.is_empty() { "Wired".to_string() } else { self.name.clone() }
            }
            _ => "Offline".to_string(),
        }
    }
}

#[proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait Manager {
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn wireless_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn primary_connection(&self) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Connection.Active",
    default_service = "org.freedesktop.NetworkManager"
)]
trait ActiveConnection {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager"
)]
trait WirelessDevice {
    #[zbus(property)]
    fn active_access_point(&self) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager"
)]
trait AccessPoint {
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;
}

async fn read_status(connection: &Connection) -> NetworkStatus {
    let Ok(manager) = ManagerProxy::new(connection).await else {
        return NetworkStatus::offline();
    };
    let wireless_enabled = manager.wireless_enabled().await.unwrap_or(true);
    let connected = manager.state().await.unwrap_or(0) >= 50;

    let primary = manager
        .primary_connection()
        .await
        .ok()
        .filter(|path| path.as_str() != "/");
    let Some(primary) = primary else {
        return NetworkStatus { connected: false, wireless_enabled, ..NetworkStatus::offline() };
    };

    let active = match ActiveConnectionProxy::builder(connection).path(primary) {
        Ok(builder) => builder.build().await.ok(),
        Err(_) => None,
    };
    let Some(active) = active else {
        return NetworkStatus { connected, wireless_enabled, ..NetworkStatus::offline() };
    };

    let raw = active.kind().await.unwrap_or_default();
    let kind = if raw.contains("wireless") {
        LinkKind::Wireless
    } else if raw.is_empty() {
        LinkKind::None
    } else {
        LinkKind::Wired
    };
    let name = active.id().await.unwrap_or_default();

    let mut strength = None;
    if kind == LinkKind::Wireless {
        for device in active.devices().await.unwrap_or_default() {
            let Ok(builder) = WirelessDeviceProxy::builder(connection).path(device) else {
                continue;
            };
            let Ok(wireless) = builder.build().await else { continue };
            let Ok(access_point) = wireless.active_access_point().await else { continue };
            if access_point.as_str() == "/" {
                continue;
            }
            let Ok(builder) = AccessPointProxy::builder(connection).path(access_point) else {
                continue;
            };
            let Ok(proxy) = builder.build().await else { continue };
            if let Ok(value) = proxy.strength().await {
                strength = Some(value);
                break;
            }
        }
    }

    NetworkStatus { kind, connected, strength, name, wireless_enabled }
}

pub fn probe() {
    pollster::block_on(async {
        let Ok(connection) = Connection::system().await else {
            println!("NET: no system bus");
            return;
        };
        let status = read_status(&connection).await;
        println!(
            "NET: kind={:?} connected={} strength={:?} name={:?}",
            status.kind, status.connected, status.strength, status.name
        );
        println!("NET: icon={} level={:?}", status.icon_name(), status.level());
        println!("NET: summary={:?}", status.summary());
        println!("NET: icon decoded={:?}", icon_source(status.icon_name()).map(|p| (p.width, p.height)));
    });
}

/// The status and its theme icon, decoded on the worker.
pub type NetworkUpdate = (NetworkStatus, Option<TrayPixmap>);

pub fn spawn(events: Sender<NetworkUpdate>) {
    if let Err(err) = std::thread::Builder::new()
        .name("spatil-network".into())
        .spawn(move || run(events))
    {
        tracing::warn!("could not start the network thread: {err}");
    }
}

fn run(tx: Sender<NetworkUpdate>) {
    pollster::block_on(async move {
        let connection = match Connection::system().await {
            Ok(connection) => connection,
            Err(err) => {
                tracing::info!("no system bus ({err}); the network module is unavailable");
                return;
            }
        };

        let rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(SERVICE)
            .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
            .map(|b| b.build());
        let mut changes = match rule {
            Ok(rule) => match MessageStream::for_match_rule(rule, &connection, None).await {
                Ok(stream) => stream,
                Err(err) => {
                    tracing::warn!("cannot watch NetworkManager: {err}");
                    return;
                }
            },
            Err(err) => {
                tracing::warn!("bad NetworkManager match rule: {err}");
                return;
            }
        };

        let mut last: Option<NetworkStatus> = None;
        publish(&connection, &tx, &mut last).await;
        while changes.next().await.is_some() {
            publish(&connection, &tx, &mut last).await;
        }
    });
}

async fn publish(
    connection: &Connection,
    tx: &Sender<NetworkUpdate>,
    last: &mut Option<NetworkStatus>,
) {
    let status = read_status(connection).await;
    if last.as_ref() == Some(&status) {
        return;
    }
    tracing::info!("network: {}", status.summary());

    let icon = icon_source(status.icon_name());
    let _ = tx.send((status.clone(), icon));
    *last = Some(status);
}

#[cfg(test)]
#[path = "tests/network.rs"]
mod tests;
