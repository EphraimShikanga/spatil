//! NetworkManager's Wi-Fi for the control centre: radio, access points, saved networks, and requests.

use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use futures_util::stream::StreamExt;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, Sender, channel};
use zbus::message::Type as MessageType;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream, proxy};

use crate::shell::control::WifiNetwork;
use crate::state::SpatilState;

const SERVICE: &str = "org.freedesktop.NetworkManager";
const DEVICE_WIFI: u32 = 2;
const ACTIVATED: u32 = 2;
const DEACTIVATED: u32 = 4;
/// NM_DEVICE_STATE_REASON_NO_SECRETS / SUPPLICANT_DISCONNECT: what a wrong PSK comes back as.
const WRONG_SECRETS: [u32; 2] = [7, 8];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetState {
    pub wifi_available: bool,
    pub wifi_on: bool,
    pub current: Option<WifiNetwork>,
    pub networks: Vec<WifiNetwork>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NetRequest {
    Scan,
    SetWireless(bool),
    Disconnect,
    ActivateSaved(String),
    Connect { ssid: String, psk: Option<String> },
}

pub enum NetEvent {
    State(NetState),
    WrongPassword(String),
}

#[proxy(interface = "org.freedesktop.NetworkManager", default_service = "org.freedesktop.NetworkManager", default_path = "/org/freedesktop/NetworkManager")]
trait Manager {
    fn get_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn activate_connection(
        &self,
        connection: &zbus::zvariant::ObjectPath<'_>,
        device: &zbus::zvariant::ObjectPath<'_>,
        specific: &zbus::zvariant::ObjectPath<'_>,
    ) -> zbus::Result<OwnedObjectPath>;
    fn add_and_activate_connection(
        &self,
        settings: HashMap<&str, HashMap<&str, Value<'_>>>,
        device: &zbus::zvariant::ObjectPath<'_>,
        specific: &zbus::zvariant::ObjectPath<'_>,
    ) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)>;
    #[zbus(property)]
    fn wireless_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_wireless_enabled(&self, on: bool) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.NetworkManager.Device", default_service = "org.freedesktop.NetworkManager")]
trait Device {
    fn disconnect(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn device_type(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn state_reason(&self) -> zbus::Result<(u32, u32)>;
}

#[proxy(interface = "org.freedesktop.NetworkManager.Device.Wireless", default_service = "org.freedesktop.NetworkManager")]
trait Wireless {
    fn get_all_access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn request_scan(&self, options: HashMap<&str, Value<'_>>) -> zbus::Result<()>;
    #[zbus(property)]
    fn active_access_point(&self) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(interface = "org.freedesktop.NetworkManager.AccessPoint", default_service = "org.freedesktop.NetworkManager")]
trait AccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;
    #[zbus(property)]
    fn frequency(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn flags(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn wpa_flags(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn rsn_flags(&self) -> zbus::Result<u32>;
}

#[proxy(interface = "org.freedesktop.NetworkManager.Settings", default_service = "org.freedesktop.NetworkManager", default_path = "/org/freedesktop/NetworkManager/Settings")]
trait Settings {
    fn list_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[proxy(interface = "org.freedesktop.NetworkManager.Settings.Connection", default_service = "org.freedesktop.NetworkManager")]
trait SavedConnection {
    fn get_settings(&self) -> zbus::Result<HashMap<String, HashMap<String, OwnedValue>>>;
    fn delete(&self) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.NetworkManager.Connection.Active", default_service = "org.freedesktop.NetworkManager")]
trait Active {
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
}

pub fn init_nm(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<std::sync::mpsc::Sender<NetRequest>> {
    let (tx, rx) = channel::<NetEvent>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(event) = event {
            match event {
                NetEvent::State(net) => state.net = net,
                NetEvent::WrongPassword(ssid) => state.wifi_wrong_password(ssid),
            }
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the Wi-Fi event source: {err}");
        return None;
    }
    let (requests, incoming) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("spatil-wifi".into())
        .spawn(move || run(tx, incoming))
        .map_err(|err| tracing::warn!("could not start the Wi-Fi thread: {err}"))
        .ok()?;
    Some(requests)
}

fn run(events: Sender<NetEvent>, requests: Receiver<NetRequest>) {
    pollster::block_on(async move {
        let connection = match Connection::system().await {
            Ok(connection) => connection,
            Err(err) => {
                tracing::info!("no system bus ({err}); the Wi-Fi panel is unavailable");
                return;
            }
        };
        let worker_conn = connection.clone();
        let worker_events = events.clone();
        let _ = std::thread::Builder::new().name("spatil-wifi-rpc".into()).spawn(move || {
            while let Ok(request) = requests.recv() {
                pollster::block_on(dispatch(&worker_conn, request, &worker_events));
            }
        });
        let rule = MatchRule::builder().msg_type(MessageType::Signal).sender(SERVICE).map(|b| b.build());
        let mut changes = match rule {
            Ok(rule) => match MessageStream::for_match_rule(rule, &connection, None).await {
                Ok(stream) => stream,
                Err(err) => {
                    tracing::warn!("cannot watch NetworkManager for Wi-Fi: {err}");
                    return;
                }
            },
            Err(err) => {
                tracing::warn!("bad NetworkManager match rule: {err}");
                return;
            }
        };
        let mut last = NetState::default();
        loop {
            let state = read(&connection).await;
            if state != last {
                let _ = events.send(NetEvent::State(state.clone()));
                last = state;
            }
            if changes.next().await.is_none() {
                break;
            }
            // Signals come in bursts during a scan; read once per burst.
            let quiet = Instant::now() + Duration::from_millis(150);
            while Instant::now() < quiet {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    });
}

async fn wifi_device(connection: &Connection) -> Option<OwnedObjectPath> {
    let manager = ManagerProxy::new(connection).await.ok()?;
    for path in manager.get_devices().await.ok()? {
        let device = DeviceProxy::builder(connection).path(path.clone()).ok()?.build().await.ok()?;
        if device.device_type().await.ok() == Some(DEVICE_WIFI) {
            return Some(path);
        }
    }
    None
}

async fn saved_connections(connection: &Connection) -> HashMap<String, OwnedObjectPath> {
    let mut out = HashMap::new();
    let Ok(settings) = SettingsProxy::new(connection).await else {
        return out;
    };
    for path in settings.list_connections().await.unwrap_or_default() {
        let Ok(builder) = SavedConnectionProxy::builder(connection).path(path.clone()) else { continue };
        let Ok(saved) = builder.build().await else { continue };
        let Ok(all) = saved.get_settings().await else { continue };
        let ssid = all
            .get("802-11-wireless")
            .and_then(|w| w.get("ssid"))
            .and_then(|v| Vec::<u8>::try_from(v.try_clone().ok()?).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).to_string());
        if let Some(ssid) = ssid {
            out.insert(ssid, path);
        }
    }
    out
}

async fn access_point(connection: &Connection, path: &OwnedObjectPath, saved: &HashMap<String, OwnedObjectPath>) -> Option<WifiNetwork> {
    let ap = AccessPointProxy::builder(connection).path(path.clone()).ok()?.build().await.ok()?;
    let ssid = crate::text::sanitize(&String::from_utf8_lossy(&ap.ssid().await.ok()?));
    let secured = ap.flags().await.unwrap_or(0) & 1 != 0
        || ap.wpa_flags().await.unwrap_or(0) != 0
        || ap.rsn_flags().await.unwrap_or(0) != 0;
    Some(WifiNetwork {
        saved: saved.contains_key(&ssid),
        ssid,
        strength: ap.strength().await.unwrap_or(0),
        secured,
        frequency_mhz: ap.frequency().await.unwrap_or(0),
    })
}

async fn read(connection: &Connection) -> NetState {
    let Ok(manager) = ManagerProxy::new(connection).await else {
        return NetState::default();
    };
    let wifi_on = manager.wireless_enabled().await.unwrap_or(false);
    let Some(device) = wifi_device(connection).await else {
        return NetState { wifi_available: false, wifi_on, ..NetState::default() };
    };
    let Ok(builder) = WirelessProxy::builder(connection).path(device) else {
        return NetState { wifi_available: true, wifi_on, ..NetState::default() };
    };
    let Ok(wireless) = builder.build().await else {
        return NetState { wifi_available: true, wifi_on, ..NetState::default() };
    };
    let saved = saved_connections(connection).await;
    let active = wireless.active_access_point().await.ok().filter(|p| p.as_str() != "/");
    let current = match &active {
        Some(path) => access_point(connection, path, &saved).await,
        None => None,
    };
    let mut networks = Vec::new();
    for path in wireless.get_all_access_points().await.unwrap_or_default() {
        if let Some(ap) = access_point(connection, &path, &saved).await {
            networks.push(ap);
        }
    }
    NetState { wifi_available: true, wifi_on, current, networks }
}

async fn dispatch(connection: &Connection, request: NetRequest, events: &Sender<NetEvent>) {
    let Ok(manager) = ManagerProxy::new(connection).await else {
        return;
    };
    let device = wifi_device(connection).await;
    let root = zbus::zvariant::ObjectPath::try_from("/").expect("root path");
    let result: zbus::Result<()> = match (&request, &device) {
        (NetRequest::SetWireless(on), _) => manager.set_wireless_enabled(*on).await,
        (NetRequest::Scan, Some(device)) => match WirelessProxy::builder(connection).path(device.clone()) {
            Ok(b) => match b.build().await {
                Ok(w) => w.request_scan(HashMap::new()).await,
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        },
        (NetRequest::Disconnect, Some(device)) => match DeviceProxy::builder(connection).path(device.clone()) {
            Ok(b) => match b.build().await {
                Ok(d) => d.disconnect().await,
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        },
        (NetRequest::ActivateSaved(ssid), Some(device)) => {
            let saved = saved_connections(connection).await;
            match saved.get(ssid) {
                Some(path) => manager.activate_connection(path, device, &root).await.map(|_| ()),
                None => Ok(()),
            }
        }
        (NetRequest::Connect { ssid, psk }, Some(device)) => {
            connect(connection, &manager, device, ssid, psk.as_deref(), events).await;
            Ok(())
        }
        (_, None) => Ok(()),
    };
    if let Err(err) = result {
        tracing::warn!("Wi-Fi {request:?} failed: {err}");
    }
}

/// AddAndActivateConnection, then wait for it to come up; a rejected PSK is reported and the
/// half-made connection removed, so a wrong password is never saved.
async fn connect(
    connection: &Connection,
    manager: &ManagerProxy<'_>,
    device: &OwnedObjectPath,
    ssid: &str,
    psk: Option<&str>,
    events: &Sender<NetEvent>,
) {
    let mut settings: HashMap<&str, HashMap<&str, Value<'_>>> = HashMap::new();
    settings.insert("802-11-wireless", HashMap::from([("ssid", Value::from(ssid.as_bytes().to_vec()))]));
    if let Some(psk) = psk {
        settings.insert(
            "802-11-wireless-security",
            HashMap::from([("key-mgmt", Value::from("wpa-psk")), ("psk", Value::from(psk.to_string()))]),
        );
    }
    let root = zbus::zvariant::ObjectPath::try_from("/").expect("root path");
    let (saved, active) = match manager.add_and_activate_connection(settings, device, &root).await {
        Ok(paths) => paths,
        Err(err) => {
            tracing::warn!("Wi-Fi: connecting to {ssid} failed: {err}");
            return;
        }
    };
    let Ok(active) = ActiveProxy::builder(connection).path(active).map(|b| b.build()) else {
        return;
    };
    let Ok(active) = active.await else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(45);
    while Instant::now() < deadline {
        match active.state().await {
            Ok(ACTIVATED) => return,
            Ok(DEACTIVATED) | Err(_) => break,
            _ => std::thread::sleep(Duration::from_millis(250)),
        }
    }
    let reason = match DeviceProxy::builder(connection).path(device.clone()) {
        Ok(b) => match b.build().await {
            Ok(d) => d.state_reason().await.map(|(_, r)| r).unwrap_or(0),
            Err(_) => 0,
        },
        Err(_) => 0,
    };
    if psk.is_some() && WRONG_SECRETS.contains(&reason) {
        if let Ok(b) = SavedConnectionProxy::builder(connection).path(saved)
            && let Ok(saved) = b.build().await
        {
            let _ = saved.delete().await;
        }
        let _ = events.send(NetEvent::WrongPassword(ssid.to_string()));
    }
}
