//! NetworkManager's Wi-Fi for the control centre: a signal-driven model of the radio, access points and activations.

use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use futures_util::stream::StreamExt;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, Sender, channel};
use zbus::message::Type as MessageType;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, Message, MessageStream};

use crate::familiar::control::WifiNetwork;
use crate::state::SpatilState;

const SERVICE: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";
const SETTINGS: &str = "/org/freedesktop/NetworkManager/Settings";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const IFACE_MANAGER: &str = "org.freedesktop.NetworkManager";
const IFACE_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const IFACE_WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const IFACE_AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const IFACE_ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const IFACE_SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const IFACE_CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";

const DEVICE_WIFI: u32 = 2;
/// NM_DEVICE_STATE_PREPARE … NM_DEVICE_STATE_ACTIVATED.
const DEVICE_PREPARE: u32 = 40;
const DEVICE_ACTIVATED: u32 = 100;
const DEVICE_FAILED: u32 = 120;
const ACTIVE_ACTIVATED: u32 = 2;
const ACTIVE_DEACTIVATED: u32 = 4;
/// NM_ACTIVE_CONNECTION_STATE_REASON_USER_DISCONNECTED.
const REASON_USER: u32 = 2;
/// NM_ACTIVE_CONNECTION_STATE_REASON_NO_SECRETS / LOGIN_FAILED.
const ACTIVE_WRONG_SECRETS: [u32; 2] = [9, 10];
/// NM_DEVICE_STATE_REASON_NO_SECRETS / SUPPLICANT_DISCONNECT: what a wrong PSK comes back as.
const DEVICE_WRONG_SECRETS: [u32; 2] = [7, 8];
/// NM_802_11_AP_SEC_KEY_MGMT_802_1X and _EAP_SUITE_B_192.
const KEY_MGMT_ENTERPRISE: u32 = 0x200 | 0x2000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetState {
    /// A Wi-Fi device exists; false is the Absent state.
    pub wifi_available: bool,
    pub wifi_on: bool,
    /// rfkill hard block (WirelessHardwareEnabled false).
    pub wifi_blocked: bool,
    /// The network joined, or being joined while `connecting`.
    pub current: Option<WifiNetwork>,
    pub connecting: bool,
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
    Failed(String),
}

/// How an activation we started ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Activated,
    WrongPassword,
    Cancelled,
    Failed,
}

/// The end of an activation from its ActiveConnection `state`/`reason` and the device's
/// StateReason; None while it is still in progress.
pub fn outcome(state: u32, active_reason: u32, device_reason: u32, typed_password: bool) -> Option<Outcome> {
    match state {
        ACTIVE_ACTIVATED => Some(Outcome::Activated),
        ACTIVE_DEACTIVATED if active_reason == REASON_USER => Some(Outcome::Cancelled),
        ACTIVE_DEACTIVATED
            if typed_password && (ACTIVE_WRONG_SECRETS.contains(&active_reason) || DEVICE_WRONG_SECRETS.contains(&device_reason)) =>
        {
            Some(Outcome::WrongPassword)
        }
        ACTIVE_DEACTIVATED => Some(Outcome::Failed),
        _ => None,
    }
}

/// (secured, enterprise) from an AP's Flags, WpaFlags and RsnFlags.
pub fn security(flags: u32, wpa: u32, rsn: u32) -> (bool, bool) {
    let enterprise = (wpa | rsn) & KEY_MGMT_ENTERPRISE != 0;
    (flags & 1 != 0 || wpa != 0 || rsn != 0, enterprise)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ap {
    pub ssid: String,
    pub strength: u8,
    pub frequency: u32,
    pub flags: u32,
    pub wpa: u32,
    pub rsn: u32,
}

impl Ap {
    pub fn from_props(props: &HashMap<String, OwnedValue>) -> Self {
        let mut ap = Self::default();
        for (name, value) in props {
            ap.apply(name, value);
        }
        ap
    }

    pub fn apply(&mut self, name: &str, value: &Value<'_>) {
        match name {
            "Ssid" => {
                if let Some(bytes) = as_bytes(value) {
                    self.ssid = crate::hud::text::sanitize(&String::from_utf8_lossy(&bytes));
                }
            }
            "Strength" => self.strength = as_u32(value).map_or(self.strength, |s| s.min(100) as u8),
            "Frequency" => self.frequency = as_u32(value).unwrap_or(self.frequency),
            "Flags" => self.flags = as_u32(value).unwrap_or(self.flags),
            "WpaFlags" => self.wpa = as_u32(value).unwrap_or(self.wpa),
            "RsnFlags" => self.rsn = as_u32(value).unwrap_or(self.rsn),
            _ => {}
        }
    }

    pub fn network(&self, saved: bool) -> WifiNetwork {
        let (secured, enterprise) = security(self.flags, self.wpa, self.rsn);
        WifiNetwork { ssid: self.ssid.clone(), strength: self.strength, secured, enterprise, frequency_mhz: self.frequency, saved }
    }
}

/// An activation Spatil asked for, until it ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    pub ssid: String,
    pub typed_password: bool,
    /// The ActiveConnection object, once NM has answered.
    pub active: Option<String>,
    /// The connection AddAndActivate made, removed again if its password was wrong.
    pub created: Option<String>,
}

/// What the worker knows of NetworkManager, kept current from signals.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub present: bool,
    pub wireless_enabled: bool,
    pub hardware_enabled: bool,
    pub device: Option<String>,
    pub device_state: u32,
    pub active_ap: Option<String>,
    pub aps: BTreeMap<String, Ap>,
    /// SSID → saved connection path.
    pub saved: HashMap<String, String>,
    pub attempt: Option<Attempt>,
}

impl Model {
    fn network_for(&self, ssid: &str) -> Option<WifiNetwork> {
        self.aps
            .values()
            .filter(|ap| ap.ssid == ssid)
            .max_by_key(|ap| ap.strength)
            .map(|ap| ap.network(self.saved.contains_key(ssid)))
    }

    pub fn state(&self) -> NetState {
        if !self.present || self.device.is_none() {
            return NetState::default();
        }
        let wifi_on = self.wireless_enabled && self.hardware_enabled;
        let networks: Vec<WifiNetwork> =
            self.aps.values().map(|ap| ap.network(self.saved.contains_key(&ap.ssid))).collect();
        let active = self.active_ap.as_ref().and_then(|p| self.aps.get(p));
        let (current, connecting) = match (&self.attempt, active) {
            (Some(attempt), _) => {
                let net = self.network_for(&attempt.ssid).unwrap_or(WifiNetwork {
                    ssid: attempt.ssid.clone(),
                    strength: 0,
                    secured: attempt.typed_password,
                    enterprise: false,
                    frequency_mhz: 0,
                    saved: self.saved.contains_key(&attempt.ssid),
                });
                (Some(net), true)
            }
            (None, Some(ap)) if self.device_state == DEVICE_ACTIVATED => (Some(ap.network(self.saved.contains_key(&ap.ssid))), false),
            (None, Some(ap)) if (DEVICE_PREPARE..DEVICE_ACTIVATED).contains(&self.device_state) => {
                (Some(ap.network(self.saved.contains_key(&ap.ssid))), true)
            }
            _ => (None, false),
        };
        NetState {
            wifi_available: true,
            wifi_on,
            wifi_blocked: !self.hardware_enabled,
            current: current.filter(|_| wifi_on),
            connecting: connecting && wifi_on,
            networks: if wifi_on { networks } else { Vec::new() },
        }
    }

    pub fn begin(&mut self, ssid: &str, typed_password: bool) {
        self.attempt = Some(Attempt { ssid: ssid.to_string(), typed_password, active: None, created: None });
    }

    /// Takes the attempt when `active` is its ActiveConnection and `state` ends it.
    pub fn settle(&mut self, active: &str, state: u32) -> Option<Attempt> {
        let ours = self.attempt.as_ref().is_some_and(|a| a.active.as_deref() == Some(active));
        if ours && (state == ACTIVE_ACTIVATED || state == ACTIVE_DEACTIVATED) { self.attempt.take() } else { None }
    }

    /// Applies one PropertiesChanged; true when the device list must be read again.
    pub fn apply_properties(&mut self, path: &str, iface: &str, changed: &HashMap<String, OwnedValue>) -> bool {
        let mut rescan = false;
        for (name, value) in changed {
            match (iface, name.as_str()) {
                (IFACE_MANAGER, "WirelessEnabled") if path == ROOT => self.wireless_enabled = as_bool(value).unwrap_or(false),
                (IFACE_MANAGER, "WirelessHardwareEnabled") if path == ROOT => {
                    self.hardware_enabled = as_bool(value).unwrap_or(self.hardware_enabled)
                }
                (IFACE_MANAGER, "Devices") if path == ROOT => rescan = true,
                (IFACE_DEVICE, "State") if self.device.as_deref() == Some(path) => {
                    self.device_state = as_u32(value).unwrap_or(0)
                }
                (IFACE_WIRELESS, "ActiveAccessPoint") if self.device.as_deref() == Some(path) => {
                    self.active_ap = as_path(value).filter(|p| p != "/")
                }
                (IFACE_AP, _) => {
                    if let Some(ap) = self.aps.get_mut(path) {
                        ap.apply(name, value);
                    }
                }
                _ => {}
            }
        }
        rescan
    }
}

fn as_u32(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(n) => Some(*n),
        Value::U8(n) => Some(*n as u32),
        Value::Value(inner) => as_u32(inner),
        _ => None,
    }
}

fn as_bool(value: &Value<'_>) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Value(inner) => as_bool(inner),
        _ => None,
    }
}

fn as_path(value: &Value<'_>) -> Option<String> {
    match value {
        Value::ObjectPath(p) => Some(p.to_string()),
        Value::Value(inner) => as_path(inner),
        _ => None,
    }
}

fn as_bytes(value: &Value<'_>) -> Option<Vec<u8>> {
    match value {
        Value::Array(a) => a.inner().iter().map(|v| if let Value::U8(b) = v { Some(*b) } else { None }).collect(),
        Value::Value(inner) => as_bytes(inner),
        _ => None,
    }
}

struct Shared {
    model: Model,
    last: Option<NetState>,
}

type Handle = Arc<Mutex<Shared>>;

fn with<R>(shared: &Handle, f: impl FnOnce(&mut Model) -> R) -> R {
    let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard.model)
}

/// Sends the state even when unchanged, to undo the compositor's optimistic update.
fn republish(shared: &Handle, events: &Sender<NetEvent>) {
    shared.lock().unwrap_or_else(|e| e.into_inner()).last = None;
    publish(shared, events);
}

fn publish(shared: &Handle, events: &Sender<NetEvent>) {
    let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.model.state();
    if guard.last.as_ref() != Some(&state) {
        let _ = events.send(NetEvent::State(state.clone()));
        guard.last = Some(state);
    }
}

pub fn init_nm(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<std::sync::mpsc::Sender<NetRequest>> {
    let (tx, rx) = channel::<NetEvent>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(event) = event {
            match event {
                NetEvent::State(net) => state.net = net,
                NetEvent::WrongPassword(ssid) => state.wifi_wrong_password(ssid),
                NetEvent::Failed(ssid) => state.wifi_failed(ssid),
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

async fn signals(connection: &Connection) -> zbus::Result<impl futures_util::Stream<Item = zbus::Result<Message>>> {
    // By path, not sender: a well-known sender would stop matching when NetworkManager restarts.
    let nm = MatchRule::builder().msg_type(MessageType::Signal).path_namespace(ROOT)?.build();
    let owner = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .add_arg(SERVICE)?
        .build();
    let nm = MessageStream::for_match_rule(nm, connection, Some(1024)).await?;
    let owner = MessageStream::for_match_rule(owner, connection, None).await?;
    Ok(futures_util::stream::select(nm, owner))
}

fn run(events: Sender<NetEvent>, requests: Receiver<NetRequest>) {
    let shared: Handle = Arc::new(Mutex::new(Shared { model: Model::default(), last: None }));
    pollster::block_on(async move {
        let connection = match Connection::system().await {
            Ok(connection) => connection,
            Err(err) => {
                tracing::info!("no system bus ({err}); Wi-Fi is absent");
                let _ = events.send(NetEvent::State(NetState::default()));
                return;
            }
        };
        let mut stream = match signals(&connection).await {
            Ok(stream) => stream,
            Err(err) => {
                tracing::warn!("cannot watch NetworkManager for Wi-Fi: {err}");
                let _ = events.send(NetEvent::State(NetState::default()));
                return;
            }
        };
        // Method calls go over their own connection: a full signal queue stops zbus reading its
        // socket, which would starve replies awaited while the stream is not being polled.
        let calls = match Connection::system().await {
            Ok(calls) => calls,
            Err(err) => {
                tracing::warn!("no second system-bus connection for Wi-Fi: {err}");
                let _ = events.send(NetEvent::State(NetState::default()));
                return;
            }
        };
        let (rpc_conn, rpc_shared, rpc_events) = (calls.clone(), shared.clone(), events.clone());
        let _ = std::thread::Builder::new().name("spatil-wifi-rpc".into()).spawn(move || {
            while let Ok(request) = requests.recv() {
                pollster::block_on(dispatch(&rpc_conn, &rpc_shared, request, &rpc_events));
            }
        });
        reload(&calls, &shared).await;
        publish(&shared, &events);
        while let Some(message) = stream.next().await {
            let Ok(message) = message else { continue };
            handle(&calls, &shared, &events, &message).await;
            publish(&shared, &events);
        }
    });
}

async fn get_all(connection: &Connection, path: &str, iface: &str) -> Option<HashMap<String, OwnedValue>> {
    let reply = connection.call_method(Some(SERVICE), path, Some(PROPERTIES), "GetAll", &(iface,)).await.ok()?;
    reply.body().deserialize().ok()
}

async fn call<B>(connection: &Connection, path: &str, iface: &str, method: &str, body: &B) -> zbus::Result<Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    connection.call_method(Some(SERVICE), path, Some(iface), method, body).await
}

async fn wifi_device(connection: &Connection) -> Option<Option<String>> {
    let reply = call(connection, ROOT, IFACE_MANAGER, "GetDevices", &()).await.ok()?;
    let devices: Vec<OwnedObjectPath> = reply.body().deserialize().ok()?;
    for path in devices {
        let props = get_all(connection, path.as_str(), IFACE_DEVICE).await.unwrap_or_default();
        if props.get("DeviceType").and_then(|v| as_u32(v)) == Some(DEVICE_WIFI) {
            return Some(Some(path.to_string()));
        }
    }
    Some(None)
}

async fn saved_connections(connection: &Connection) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(reply) = call(connection, SETTINGS, IFACE_SETTINGS, "ListConnections", &()).await else {
        return out;
    };
    let paths: Vec<OwnedObjectPath> = reply.body().deserialize().unwrap_or_default();
    for path in paths {
        let Ok(reply) = call(connection, path.as_str(), IFACE_CONNECTION, "GetSettings", &()).await else { continue };
        let Ok(all) = reply.body().deserialize::<HashMap<String, HashMap<String, OwnedValue>>>() else { continue };
        let ssid = all.get("802-11-wireless").and_then(|w| w.get("ssid")).and_then(|v| as_bytes(v));
        if let Some(bytes) = ssid {
            out.insert(crate::hud::text::sanitize(&String::from_utf8_lossy(&bytes)), path.to_string());
        }
    }
    out
}

/// Reads everything once: at start, when NetworkManager (re)appears, and when devices change.
async fn reload(connection: &Connection, shared: &Handle) {
    let manager = get_all(connection, ROOT, IFACE_MANAGER).await;
    let device = wifi_device(connection).await;
    let (Some(manager), Some(device)) = (manager, device) else {
        with(shared, |m| *m = Model::default());
        return;
    };
    let mut fresh = Model {
        present: true,
        wireless_enabled: manager.get("WirelessEnabled").and_then(|v| as_bool(v)).unwrap_or(false),
        hardware_enabled: manager.get("WirelessHardwareEnabled").and_then(|v| as_bool(v)).unwrap_or(true),
        device: device.clone(),
        ..Model::default()
    };
    if let Some(device) = device.as_deref() {
        let dev = get_all(connection, device, IFACE_DEVICE).await.unwrap_or_default();
        fresh.device_state = dev.get("State").and_then(|v| as_u32(v)).unwrap_or(0);
        let wireless = get_all(connection, device, IFACE_WIRELESS).await.unwrap_or_default();
        fresh.active_ap = wireless.get("ActiveAccessPoint").and_then(|v| as_path(v)).filter(|p| p != "/");
        let aps: Vec<OwnedObjectPath> = match call(connection, device, IFACE_WIRELESS, "GetAllAccessPoints", &()).await {
            Ok(reply) => reply.body().deserialize().unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        for path in aps {
            if let Some(props) = get_all(connection, path.as_str(), IFACE_AP).await {
                fresh.aps.insert(path.to_string(), Ap::from_props(&props));
            }
        }
        fresh.saved = saved_connections(connection).await;
    }
    with(shared, |m| {
        fresh.attempt = m.attempt.take();
        *m = fresh;
    });
}

async fn handle(connection: &Connection, shared: &Handle, events: &Sender<NetEvent>, message: &Message) {
    let header = message.header();
    let path = header.path().map(|p| p.to_string()).unwrap_or_default();
    let iface = header.interface().map(|i| i.to_string()).unwrap_or_default();
    let member = header.member().map(|m| m.to_string()).unwrap_or_default();
    match (iface.as_str(), member.as_str()) {
        ("org.freedesktop.DBus", "NameOwnerChanged") => {
            let Ok((_, _, owner)) = message.body().deserialize::<(String, String, String)>() else { return };
            if owner.is_empty() {
                with(shared, |m| *m = Model::default());
            } else {
                reload(connection, shared).await;
            }
        }
        (PROPERTIES, "PropertiesChanged") => {
            let Ok((changed_iface, changed, _)) = message.body().deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
            else {
                return;
            };
            if with(shared, |m| m.apply_properties(&path, &changed_iface, &changed)) {
                reload(connection, shared).await;
            }
            // The device can fail without the ActiveConnection ever reporting DEACTIVATED.
            let failed = with(shared, |m| {
                m.attempt.as_ref().and_then(|a| a.active.clone()).filter(|_| m.device_state == DEVICE_FAILED)
            });
            if let Some(active) = failed {
                settle(connection, shared, events, &active, ACTIVE_DEACTIVATED, 0).await;
            }
        }
        (IFACE_WIRELESS, "AccessPointAdded") => {
            let Ok(ap) = message.body().deserialize::<OwnedObjectPath>() else { return };
            if with(shared, |m| m.device.as_deref() != Some(path.as_str())) {
                return;
            }
            if let Some(props) = get_all(connection, ap.as_str(), IFACE_AP).await {
                with(shared, |m| m.aps.insert(ap.to_string(), Ap::from_props(&props)));
            }
        }
        (IFACE_WIRELESS, "AccessPointRemoved") => {
            if let Ok(ap) = message.body().deserialize::<OwnedObjectPath>() {
                with(shared, |m| m.aps.remove(ap.as_str()));
            }
        }
        (IFACE_SETTINGS, "NewConnection" | "ConnectionRemoved") | (IFACE_CONNECTION, "Updated") => {
            let saved = saved_connections(connection).await;
            with(shared, |m| m.saved = saved);
        }
        (IFACE_ACTIVE, "StateChanged") => {
            if let Ok((state, reason)) = message.body().deserialize::<(u32, u32)>() {
                settle(connection, shared, events, &path, state, reason).await;
            }
        }
        _ => {}
    }
}

/// Ends the attempt whose ActiveConnection is `active` once `state` says so, and reports why.
async fn settle(connection: &Connection, shared: &Handle, events: &Sender<NetEvent>, active: &str, state: u32, reason: u32) {
    let Some(attempt) = with(shared, |m| m.settle(active, state)) else {
        return;
    };
    let device = with(shared, |m| m.device.clone());
    let device_reason = match device.as_deref() {
        Some(device) if state == ACTIVE_DEACTIVATED => get_all(connection, device, IFACE_DEVICE)
            .await
            .and_then(|p| p.get("StateReason").and_then(|v| reason_of(v)))
            .unwrap_or(0),
        _ => 0,
    };
    publish(shared, events);
    match outcome(state, reason, device_reason, attempt.typed_password) {
        Some(Outcome::WrongPassword) => {
            if let Some(created) = attempt.created.as_deref() {
                let _ = call(connection, created, IFACE_CONNECTION, "Delete", &()).await;
            }
            let _ = events.send(NetEvent::WrongPassword(attempt.ssid));
        }
        Some(Outcome::Failed) => {
            tracing::info!("Wi-Fi: activating {} failed (reason {reason}, device reason {device_reason})", attempt.ssid);
            let _ = events.send(NetEvent::Failed(attempt.ssid));
        }
        _ => {}
    }
}

fn reason_of(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::Structure(s) => s.fields().get(1).and_then(as_u32),
        Value::Value(inner) => reason_of(inner),
        _ => None,
    }
}

async fn dispatch(connection: &Connection, shared: &Handle, request: NetRequest, events: &Sender<NetEvent>) {
    let (device, wifi_on, blocked) = with(shared, |m| (m.device.clone(), m.wireless_enabled && m.hardware_enabled, !m.hardware_enabled));
    let result: zbus::Result<()> = match (&request, device.as_deref()) {
        (NetRequest::SetWireless(_), _) if blocked => Ok(()),
        (NetRequest::SetWireless(on), _) => {
            let set = connection
                .call_method(Some(SERVICE), ROOT, Some(PROPERTIES), "Set", &(IFACE_MANAGER, "WirelessEnabled", Value::from(*on)))
                .await
                .map(|_| ());
            if set.is_err() {
                republish(shared, events);
            }
            set
        }
        (NetRequest::Scan, Some(device)) if wifi_on => {
            call(connection, device, IFACE_WIRELESS, "RequestScan", &(HashMap::<&str, Value<'_>>::new(),)).await.map(|_| ())
        }
        (NetRequest::Disconnect, Some(device)) => {
            with(shared, |m| m.attempt = None);
            publish(shared, events);
            call(connection, device, IFACE_DEVICE, "Disconnect", &()).await.map(|_| ())
        }
        (NetRequest::ActivateSaved(ssid), Some(device)) => {
            let saved = with(shared, |m| m.saved.get(ssid).cloned());
            match saved {
                Some(saved) => {
                    activate(connection, shared, events, device, ssid, None, Some(saved)).await;
                    Ok(())
                }
                None => {
                    republish(shared, events);
                    let _ = events.send(NetEvent::Failed(ssid.clone()));
                    Ok(())
                }
            }
        }
        (NetRequest::Connect { ssid, psk }, Some(device)) => {
            activate(connection, shared, events, device, ssid, psk.as_deref(), None).await;
            Ok(())
        }
        (NetRequest::ActivateSaved(ssid) | NetRequest::Connect { ssid, .. }, None) => {
            republish(shared, events);
            let _ = events.send(NetEvent::Failed(ssid.clone()));
            Ok(())
        }
        _ => Ok(()),
    };
    if let Err(err) = result {
        tracing::warn!("Wi-Fi {:?} failed: {err}", redacted(&request));
    }
}

fn redacted(request: &NetRequest) -> NetRequest {
    match request {
        NetRequest::Connect { ssid, psk } => NetRequest::Connect { ssid: ssid.clone(), psk: psk.as_ref().map(|_| "…".into()) },
        other => other.clone(),
    }
}

/// Starts an activation (a saved connection, or AddAndActivate with an optional PSK); its end
/// arrives as the ActiveConnection's StateChanged.
#[allow(clippy::too_many_arguments)]
async fn activate(
    connection: &Connection,
    shared: &Handle,
    events: &Sender<NetEvent>,
    device: &str,
    ssid: &str,
    psk: Option<&str>,
    saved: Option<String>,
) {
    with(shared, |m| m.begin(ssid, psk.is_some()));
    publish(shared, events);
    let device_path = zbus::zvariant::ObjectPath::try_from(device).ok();
    let root = zbus::zvariant::ObjectPath::from_static_str_unchecked("/");
    let Some(device_path) = device_path else { return };
    let reply = match saved.as_deref().and_then(|s| zbus::zvariant::ObjectPath::try_from(s).ok()) {
        Some(saved) => call(connection, ROOT, IFACE_MANAGER, "ActivateConnection", &(saved, device_path, root))
            .await
            .and_then(|r| r.body().deserialize::<OwnedObjectPath>())
            .map(|active| (None, active)),
        None => {
            let mut settings: HashMap<&str, HashMap<&str, Value<'_>>> = HashMap::new();
            settings.insert("802-11-wireless", HashMap::from([("ssid", Value::from(ssid.as_bytes().to_vec()))]));
            if let Some(psk) = psk {
                settings.insert(
                    "802-11-wireless-security",
                    HashMap::from([("key-mgmt", Value::from("wpa-psk")), ("psk", Value::from(psk.to_string()))]),
                );
            }
            call(connection, ROOT, IFACE_MANAGER, "AddAndActivateConnection", &(settings, device_path, root))
                .await
                .and_then(|r| r.body().deserialize::<(OwnedObjectPath, OwnedObjectPath)>())
                .map(|(created, active)| (Some(created), active))
        }
    };
    let (created, active) = match reply {
        Ok(paths) => paths,
        Err(err) => {
            tracing::warn!("Wi-Fi: activating {ssid} failed: {err}");
            let wrong = psk.is_some() && is_invalid_psk(&err);
            with(shared, |m| m.attempt = None);
            republish(shared, events);
            let _ = events.send(if wrong { NetEvent::WrongPassword(ssid.into()) } else { NetEvent::Failed(ssid.into()) });
            return;
        }
    };
    let active = active.to_string();
    let still_wanted = with(shared, |m| match m.attempt.as_mut().filter(|a| a.ssid == ssid) {
        Some(attempt) => {
            attempt.active = Some(active.clone());
            attempt.created = created.map(|c| c.to_string()).filter(|_| psk.is_some());
            true
        }
        None => false,
    });
    // Cancel queued behind this call cleared the attempt before NM had started activating.
    if !still_wanted {
        if let Ok(path) = zbus::zvariant::ObjectPath::try_from(active.as_str()) {
            let _ = call(connection, ROOT, IFACE_MANAGER, "DeactivateConnection", &(path,)).await;
        }
        return;
    }
    // StateChanged may have fired before `active` was recorded; read it once to catch up. A
    // connection already gone counts as deactivated.
    let state = get_all(connection, &active, IFACE_ACTIVE).await.and_then(|p| p.get("State").and_then(|v| as_u32(v)));
    settle(connection, shared, events, &active, state.unwrap_or(ACTIVE_DEACTIVATED), 0).await;
}

/// NM refuses a malformed PSK (under 8 characters) before trying it.
fn is_invalid_psk(err: &zbus::Error) -> bool {
    match err {
        zbus::Error::MethodError(name, detail, _) => {
            name.as_str() == "org.freedesktop.NetworkManager.Settings.Connection.InvalidProperty"
                && detail.as_deref().is_some_and(|d| d.contains("psk"))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(v: Value<'_>) -> OwnedValue {
        OwnedValue::try_from(v).expect("owned value")
    }

    fn ap(ssid: &str, strength: u8, freq: u32, rsn: u32) -> Ap {
        Ap { ssid: ssid.into(), strength, frequency: freq, flags: (rsn != 0) as u32, wpa: 0, rsn }
    }

    fn model() -> Model {
        let mut m = Model {
            present: true,
            wireless_enabled: true,
            hardware_enabled: true,
            device: Some("/dev/3".into()),
            device_state: 30,
            ..Model::default()
        };
        m.aps.insert("/ap/1".into(), ap("Home", 40, 2437, 0x188));
        m.aps.insert("/ap/2".into(), ap("Home", 75, 5180, 0x188));
        m.aps.insert("/ap/3".into(), ap("Eduroam", 60, 5240, 0x388));
        m
    }

    #[test]
    fn access_point_properties_parse_from_dbus_values() {
        let props = HashMap::from([
            ("Ssid".to_string(), owned(Value::from(b"Kamau_Home".to_vec()))),
            ("Strength".to_string(), owned(Value::from(82u8))),
            ("Frequency".to_string(), owned(Value::from(2437u32))),
            ("Flags".to_string(), owned(Value::from(1u32))),
            ("RsnFlags".to_string(), owned(Value::from(0x188u32))),
        ]);
        let ap = Ap::from_props(&props);
        assert_eq!((ap.ssid.as_str(), ap.strength, ap.frequency), ("Kamau_Home", 82, 2437));
        let net = ap.network(false);
        assert!(net.secured && !net.enterprise);
        assert_eq!(crate::familiar::wifi_panel::band_name(net.frequency_mhz), "2.4 GHz");
    }

    #[test]
    fn enterprise_is_the_8021x_key_management_bit() {
        assert_eq!(security(0, 0, 0), (false, false), "open");
        assert_eq!(security(1, 0, 0), (true, false), "WEP");
        assert_eq!(security(1, 0, 0x188), (true, false), "WPA2-PSK");
        assert_eq!(security(1, 0, 0x488), (true, false), "WPA3-SAE");
        assert_eq!(security(1, 0x388, 0), (true, true), "WPA-Enterprise");
        assert_eq!(security(1, 0, 0x388), (true, true), "WPA2-Enterprise");
        assert_eq!(security(1, 0, 0x2000), (true, true), "Suite B 192");
    }

    #[test]
    fn strength_changes_arrive_as_properties_changed() {
        let mut m = model();
        m.device_state = DEVICE_ACTIVATED;
        m.active_ap = Some("/ap/2".into());
        let changed = HashMap::from([("Strength".to_string(), owned(Value::from(33u8)))]);
        assert!(!m.apply_properties("/ap/2", IFACE_AP, &changed));
        assert_eq!(m.state().current.map(|n| n.strength), Some(33));
        let devices = HashMap::from([("Devices".to_string(), owned(Value::from(Vec::<u32>::new())))]);
        assert!(m.apply_properties(ROOT, IFACE_MANAGER, &devices), "a device change rereads");
    }

    #[test]
    fn a_hard_block_reads_off_and_blocked() {
        let mut m = model();
        let changed = HashMap::from([("WirelessHardwareEnabled".to_string(), owned(Value::from(false)))]);
        m.apply_properties(ROOT, IFACE_MANAGER, &changed);
        let s = m.state();
        assert!(s.wifi_available && !s.wifi_on && s.wifi_blocked);
        assert!(s.networks.is_empty() && s.current.is_none());
    }

    #[test]
    fn no_device_or_no_networkmanager_is_absent() {
        assert!(!Model::default().state().wifi_available);
        let m = Model { device: None, ..model() };
        assert_eq!(m.state(), NetState::default());
    }

    #[test]
    fn connecting_shows_the_target_at_once_and_activated_makes_it_current() {
        let mut m = model();
        m.begin("Home", true);
        let s = m.state();
        assert!(s.connecting);
        assert_eq!(s.current.as_ref().map(|n| (n.ssid.as_str(), n.strength)), Some(("Home", 75)), "the strongest BSS");
        assert_eq!(m.settle("/active/9", ACTIVE_ACTIVATED), None, "not ours until NM names it");
        m.attempt.as_mut().unwrap().active = Some("/active/9".into());
        assert_eq!(m.settle("/active/9", 1), None, "still activating");
        m.device_state = DEVICE_ACTIVATED;
        m.active_ap = Some("/ap/2".into());
        assert!(m.settle("/active/9", ACTIVE_ACTIVATED).is_some());
        let s = m.state();
        assert!(!s.connecting);
        assert_eq!(s.current.map(|n| n.ssid), Some("Home".into()));
    }

    #[test]
    fn an_unknown_target_still_shows_while_connecting() {
        let mut m = model();
        m.begin("Hidden-Cafe", false);
        let s = m.state();
        assert_eq!(s.current.map(|n| (n.ssid, n.secured)), Some(("Hidden-Cafe".into(), false)));
    }

    #[test]
    fn an_activation_started_elsewhere_reads_as_connecting() {
        let mut m = model();
        m.active_ap = Some("/ap/3".into());
        m.device_state = 70;
        let s = m.state();
        assert!(s.connecting);
        assert_eq!(s.current.map(|n| (n.ssid, n.enterprise)), Some(("Eduroam".into(), true)));
    }

    #[test]
    fn outcomes_tell_a_wrong_password_from_other_failures() {
        assert_eq!(outcome(1, 0, 0, true), None);
        assert_eq!(outcome(ACTIVE_ACTIVATED, 0, 0, true), Some(Outcome::Activated));
        assert_eq!(outcome(ACTIVE_DEACTIVATED, 9, 0, true), Some(Outcome::WrongPassword));
        assert_eq!(outcome(ACTIVE_DEACTIVATED, 0, 7, true), Some(Outcome::WrongPassword));
        assert_eq!(outcome(ACTIVE_DEACTIVATED, 9, 7, false), Some(Outcome::Failed), "a saved connection has no typed password");
        assert_eq!(outcome(ACTIVE_DEACTIVATED, 6, 0, true), Some(Outcome::Failed), "timeout");
        assert_eq!(outcome(ACTIVE_DEACTIVATED, REASON_USER, 0, true), Some(Outcome::Cancelled));
    }
}
