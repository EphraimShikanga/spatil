//! BlueZ for the control centre: adapter, rfkill, devices, battery, agent and requests.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use futures_util::stream::StreamExt;
use zbus::message::{Message, Type as MessageType};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream, interface};

const SERVICE: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const AGENT_PATH: &str = "/org/spatil/bluez/agent";
const RFKILL_SYSFS: &str = "/sys/class/rfkill";
const RFKILL_TYPE_ALL: u8 = 0;
const RFKILL_TYPE_BLUETOOTH: u8 = 2;
const RFKILL_OP_CHANGE_ALL: u8 = 3;
const NEARBY_MAX: usize = 5;

pub const CODE_NOTE: &str = "Pairing with a code isn't built yet";

type Props = HashMap<String, OwnedValue>;
type Interfaces = HashMap<String, Props>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Connected,
    Paired,
    Nearby,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceIcon {
    Headphones,
    Keyboard,
    Speaker,
    Phone,
    Generic,
}

impl DeviceIcon {
    pub fn from_bluez(icon: Option<&str>) -> Self {
        match icon {
            Some("audio-headphones" | "audio-headset") => Self::Headphones,
            Some("input-keyboard") => Self::Keyboard,
            Some("audio-card" | "audio-speakers") => Self::Speaker,
            Some("phone") => Self::Phone,
            _ => Self::Generic,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Headphones => "bt-headphones",
            Self::Keyboard => "bt-keyboard",
            Self::Speaker => "bt-speaker",
            Self::Phone => "bt-phone",
            Self::Generic => "bt-device",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    Connecting,
    Pairing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
    Disabled,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rfkill {
    pub present: bool,
    pub soft: bool,
    pub hard: bool,
}

/// Aggregates every `bluetooth` entry under `root` (normally `/sys/class/rfkill`).
pub fn read_rfkill(root: &Path) -> Rfkill {
    let mut out = Rfkill::default();
    let Ok(entries) = std::fs::read_dir(root) else { return out };
    let read = |dir: &Path, file: &str| std::fs::read_to_string(dir.join(file)).map(|s| s.trim().to_string()).unwrap_or_default();
    for entry in entries.flatten() {
        let dir = entry.path();
        if read(&dir, "type") != "bluetooth" {
            continue;
        }
        out.present = true;
        out.soft |= read(&dir, "soft") == "1";
        out.hard |= read(&dir, "hard") == "1";
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Adapter {
    pub path: String,
    pub powered: bool,
    pub discovering: bool,
    /// BlueZ ≥ 5.64: "on", "off", "off-enabling", "on-disabling", "off-blocked".
    pub power_state: Option<String>,
}

impl Adapter {
    fn apply(&mut self, changed: &Props, invalidated: &[String]) {
        for (key, value) in changed {
            match key.as_str() {
                "Powered" => self.powered = flag(value),
                "Discovering" => self.discovering = flag(value),
                "PowerState" => self.power_state = text(value),
                _ => {}
            }
        }
        if invalidated.iter().any(|k| k == "PowerState") {
            self.power_state = None;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    pub path: String,
    pub address: String,
    pub alias: Option<String>,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub battery: Option<u8>,
    /// Only used to pick the strongest Nearby devices; always `None` in a published snapshot.
    pub rssi: Option<i16>,
}

impl Device {
    pub fn from_props(path: &str, props: &Props) -> Self {
        let mut device = Self { path: path.to_string(), ..Self::default() };
        device.apply(props, &[]);
        device
    }

    fn apply(&mut self, changed: &Props, invalidated: &[String]) {
        for (key, value) in changed {
            match key.as_str() {
                "Address" => self.address = text(value).unwrap_or_default(),
                "Alias" => self.alias = text(value),
                "Name" => self.name = text(value),
                "Icon" => self.icon = text(value),
                "Paired" => self.paired = flag(value),
                "Connected" => self.connected = flag(value),
                "Trusted" => self.trusted = flag(value),
                "RSSI" => self.rssi = value.downcast_ref::<i16>().ok(),
                _ => {}
            }
        }
        for key in invalidated {
            match key.as_str() {
                "Alias" => self.alias = None,
                "Name" => self.name = None,
                "Icon" => self.icon = None,
                "RSSI" => self.rssi = None,
                _ => {}
            }
        }
    }

    pub fn group(&self) -> Option<Group> {
        if self.connected {
            Some(Group::Connected)
        } else if self.paired {
            Some(Group::Paired)
        } else if self.name.as_deref().is_some_and(|n| !n.trim().is_empty()) {
            Some(Group::Nearby)
        } else {
            None
        }
    }

    pub fn label(&self) -> String {
        self.alias.clone().or_else(|| self.name.clone()).unwrap_or_else(|| self.address.clone())
    }

    pub fn icon(&self) -> DeviceIcon {
        DeviceIcon::from_bluez(self.icon.as_deref())
    }

    /// `playing` holds the addresses with an active PipeWire sink stream (`api.bluez5.address`).
    pub fn detail(&self, playing: &HashSet<String>) -> String {
        if !self.connected {
            return if self.paired { "Not connected" } else { "Not paired" }.to_string();
        }
        let head = match self.battery {
            Some(p) => format!("Battery {p}%"),
            None => "Connected".to_string(),
        };
        if playing.iter().any(|a| a.eq_ignore_ascii_case(&self.address)) { format!("{head} · playing sound") } else { head }
    }
}

/// Everything BlueZ exports, kept current from signals.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    adapters: BTreeMap<String, Adapter>,
    devices: BTreeMap<String, Device>,
    batteries: HashMap<String, u8>,
}

impl Model {
    pub fn from_managed(objects: &HashMap<String, Interfaces>) -> Self {
        let mut model = Self::default();
        for (path, interfaces) in objects {
            model.interfaces_added(path, interfaces);
        }
        model
    }

    pub fn interfaces_added(&mut self, path: &str, interfaces: &Interfaces) {
        if let Some(props) = interfaces.get(ADAPTER) {
            let adapter = self.adapters.entry(path.to_string()).or_insert_with(|| Adapter { path: path.to_string(), ..Adapter::default() });
            adapter.apply(props, &[]);
        }
        if let Some(props) = interfaces.get(DEVICE) {
            self.devices.insert(path.to_string(), Device::from_props(path, props));
        }
        if let Some(p) = interfaces.get(BATTERY).and_then(|props| props.get("Percentage")).and_then(byte) {
            self.batteries.insert(path.to_string(), p);
        }
    }

    pub fn interfaces_removed(&mut self, path: &str, names: &[String]) {
        for name in names {
            match name.as_str() {
                ADAPTER => {
                    self.adapters.remove(path);
                }
                DEVICE => {
                    self.devices.remove(path);
                }
                BATTERY => {
                    self.batteries.remove(path);
                }
                _ => {}
            }
        }
    }

    pub fn properties_changed(&mut self, path: &str, interface: &str, changed: &Props, invalidated: &[String]) {
        match interface {
            ADAPTER => {
                if let Some(adapter) = self.adapters.get_mut(path) {
                    adapter.apply(changed, invalidated);
                }
            }
            DEVICE => {
                if let Some(device) = self.devices.get_mut(path) {
                    device.apply(changed, invalidated);
                }
            }
            BATTERY => {
                if let Some(p) = changed.get("Percentage").and_then(byte) {
                    self.batteries.insert(path.to_string(), p);
                } else if invalidated.iter().any(|k| k == "Percentage") {
                    self.batteries.remove(path);
                }
            }
            _ => {}
        }
    }

    pub fn adapter(&self) -> Option<&Adapter> {
        self.adapters.values().next()
    }

    fn device(&self, path: &str) -> Option<&Device> {
        self.devices.get(path)
    }

    /// `None` is the Absent state: BlueZ runs but has no adapter.
    pub fn snapshot(&self, rfkill: Rfkill, pending: &BTreeMap<String, Pending>) -> Option<BluezState> {
        let adapter = self.adapter()?.clone();
        let prefix = format!("{}/", adapter.path);
        let mine = || self.devices.values().filter(|d| d.path.starts_with(&prefix));
        let mut nearby: Vec<&Device> = mine().filter(|d| d.group() == Some(Group::Nearby)).collect();
        nearby.sort_by_key(|d| std::cmp::Reverse(d.rssi.map_or(i32::MIN, i32::from)));
        nearby.truncate(NEARBY_MAX);
        // RSSI is cleared so its constant churn during discovery doesn't republish the state.
        let mut devices: Vec<Device> = mine()
            .filter(|d| matches!(d.group(), Some(Group::Connected | Group::Paired)))
            .chain(nearby)
            .map(|d| Device { battery: self.batteries.get(&d.path).copied(), rssi: None, ..d.clone() })
            .collect();
        devices.sort_by(|a, b| a.label().to_lowercase().cmp(&b.label().to_lowercase()).then_with(|| a.path.cmp(&b.path)));
        let pending = pending.iter().filter(|(p, _)| devices.iter().any(|d| &d.path == *p)).map(|(p, s)| (p.clone(), *s)).collect();
        Some(BluezState { adapter, rfkill, devices, pending })
    }
}

/// What the Bluetooth panel and the overview tile read.
#[derive(Debug, Clone, PartialEq)]
pub struct BluezState {
    pub adapter: Adapter,
    pub rfkill: Rfkill,
    /// Sorted by label; only devices that fall in a group, and at most the 5 strongest Nearby.
    pub devices: Vec<Device>,
    pub pending: BTreeMap<String, Pending>,
}

impl BluezState {
    pub fn on(&self) -> bool {
        self.adapter.powered && !self.rfkill.soft && !self.rfkill.hard
    }

    pub fn switch(&self) -> Switch {
        if self.rfkill.hard {
            Switch::Disabled
        } else if self.on() {
            Switch::On
        } else {
            Switch::Off
        }
    }

    pub fn searching(&self) -> bool {
        self.adapter.discovering
    }

    pub fn group(&self, group: Group) -> Vec<&Device> {
        self.devices.iter().filter(|d| d.group() == Some(group)).collect()
    }

    /// The button label and whether it is clickable.
    pub fn action(&self, device: &Device) -> (&'static str, bool) {
        match self.pending.get(&device.path) {
            Some(Pending::Connecting) => ("Connecting…", false),
            Some(Pending::Pairing) => ("Pairing…", false),
            None => match device.group() {
                Some(Group::Connected) => ("Disconnect", true),
                Some(Group::Paired) => ("Connect", true),
                _ => ("Pair", true),
            },
        }
    }

    pub fn overview_detail(&self) -> String {
        if !self.on() {
            return "Off".to_string();
        }
        self.group(Group::Connected).first().map(|d| d.label()).unwrap_or_else(|| "On".to_string())
    }
}

/// The overview tile's detail; `None` is the Absent state.
pub fn overview_detail(state: Option<&BluezState>) -> String {
    state.map(BluezState::overview_detail).unwrap_or_else(|| "Unavailable".to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub enum BtEvent {
    /// No system bus, no `org.bluez`, or no adapter.
    Absent,
    State(BluezState),
    /// The agent rejected a code request for this device; show [`CODE_NOTE`].
    CodeNeeded(String),
    /// A Connect or Pair failed; show the text as a placeholder note.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum BtRequest {
    SetPowered(bool),
    StartDiscovery,
    StopDiscovery,
    Connect(String),
    Disconnect(String),
    Pair(String),
    CancelPairing(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PowerPlan {
    Refuse,
    Unblock,
    Set,
}

fn power_plan(on: bool, rfkill: Rfkill) -> PowerPlan {
    match (on, rfkill.hard, rfkill.soft) {
        (true, true, _) => PowerPlan::Refuse,
        (true, false, true) => PowerPlan::Unblock,
        _ => PowerPlan::Set,
    }
}

/// After an rfkill unblock, power on once BlueZ itself no longer sees the block.
fn ready_after_unblock(adapter: Option<&Adapter>, rfkill: Rfkill) -> bool {
    !rfkill.soft
        && !rfkill.hard
        && adapter.is_some_and(|a| !a.powered && a.power_state.as_deref() != Some("off-blocked"))
}

fn flag(value: &OwnedValue) -> bool {
    value.downcast_ref::<bool>().unwrap_or(false)
}

fn text(value: &OwnedValue) -> Option<String> {
    value.downcast_ref::<&str>().ok().map(str::to_string)
}

fn byte(value: &OwnedValue) -> Option<u8> {
    value.downcast_ref::<u8>().ok()
}

// ---- Worker ----

#[derive(Default)]
struct Inner {
    /// Nothing is published before the first GetManagedObjects settles, so startup never flashes Absent.
    ready: bool,
    /// org.bluez's unique name; signals from anyone else on the watched paths are ignored.
    owner: Option<String>,
    model: Model,
    rfkill: Rfkill,
    pending: BTreeMap<String, Pending>,
    /// Devices whose code request the agent rejected; their Pair failure is already explained.
    code_rejected: HashSet<String>,
    discovery_wanted: bool,
    power_after_unblock: bool,
    last: Option<Option<BluezState>>,
}

struct Shared {
    inner: Mutex<Inner>,
    events: calloop::channel::Sender<BtEvent>,
    requests: std::sync::mpsc::Sender<BtRequest>,
}

impl Shared {
    fn update(&self, f: impl FnOnce(&mut Inner)) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let was_powered = inner.model.adapter().is_some_and(|a| a.powered);
        f(&mut inner);
        // A connect BlueZ reported as already in progress ends when the device says so.
        let Inner { pending, model, .. } = &mut *inner;
        pending.retain(|path, p| {
            let device = model.devices.get(path);
            !matches!((p, device), (Pending::Connecting, Some(d)) if d.connected)
        });
        let adapter = inner.model.adapter().cloned();
        if adapter.as_ref().is_some_and(|a| a.powered) {
            inner.power_after_unblock = false;
            if !was_powered && inner.discovery_wanted {
                let _ = self.requests.send(BtRequest::StartDiscovery);
            }
        } else if inner.power_after_unblock && ready_after_unblock(adapter.as_ref(), inner.rfkill) {
            inner.power_after_unblock = false;
            let _ = self.requests.send(BtRequest::SetPowered(true));
        }
        if !inner.ready {
            return;
        }
        let snapshot = if inner.owner.is_some() { inner.model.snapshot(inner.rfkill, &inner.pending) } else { None };
        if inner.last.as_ref() == Some(&snapshot) {
            return;
        }
        let _ = self.events.send(match &snapshot {
            Some(state) => BtEvent::State(state.clone()),
            None => BtEvent::Absent,
        });
        inner.last = Some(snapshot);
    }

    fn read<T>(&self, f: impl FnOnce(&Inner) -> T) -> T {
        f(&self.inner.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn label(&self, path: &str) -> String {
        self.read(|i| i.model.device(path).map(Device::label)).unwrap_or_else(|| path.to_string())
    }
}

pub fn spawn(events: calloop::channel::Sender<BtEvent>) -> Option<std::sync::mpsc::Sender<BtRequest>> {
    let (requests, incoming) = std::sync::mpsc::channel();
    let shared = Arc::new(Shared { inner: Mutex::new(Inner::default()), events, requests: requests.clone() });
    std::thread::Builder::new()
        .name("spatil-bluetooth".into())
        .spawn(move || run(shared, incoming))
        .map_err(|err| tracing::warn!("could not start the Bluetooth thread: {err}"))
        .ok()?;
    Some(requests)
}

async fn signals(connection: &Connection) -> zbus::Result<impl futures_util::Stream<Item = zbus::Result<Message>>> {
    // By path, not sender: a well-known sender would stop matching when bluetoothd restarts.
    let objects = MatchRule::builder().msg_type(MessageType::Signal).path_namespace("/org/bluez")?.build();
    let manager = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .path("/")?
        .interface("org.freedesktop.DBus.ObjectManager")?
        .build();
    let owner = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .add_arg(SERVICE)?
        .build();
    let objects = MessageStream::for_match_rule(objects, connection, Some(1024)).await?;
    let manager = MessageStream::for_match_rule(manager, connection, Some(1024)).await?;
    let owner = MessageStream::for_match_rule(owner, connection, None).await?;
    Ok(futures_util::stream::select(futures_util::stream::select(objects, manager), owner))
}

fn run(shared: Arc<Shared>, requests: Receiver<BtRequest>) {
    let rfkill_shared = shared.clone();
    let _ = std::thread::Builder::new().name("spatil-bluetooth-rfkill".into()).spawn(move || watch_rfkill(rfkill_shared));
    pollster::block_on(async move {
        let absent = |why: String| {
            tracing::info!("bluetooth: {why}; Bluetooth is absent");
            shared.update(|i| i.ready = true);
        };
        let connection = match Connection::system().await {
            Ok(connection) => connection,
            Err(err) => return absent(format!("no system bus ({err})")),
        };
        let mut stream = match signals(&connection).await {
            Ok(stream) => stream,
            Err(err) => return absent(format!("cannot watch BlueZ ({err})")),
        };
        // Calls, the agent and the request thread use their own connection: a full signal queue
        // stops zbus reading its socket, which would starve their replies.
        let calls = match Connection::system().await {
            Ok(calls) => calls,
            Err(err) => return absent(format!("no second system-bus connection ({err})")),
        };
        let rpc_conn = calls.clone();
        let rpc_shared = shared.clone();
        let _ = std::thread::Builder::new().name("spatil-bluetooth-rpc".into()).spawn(move || {
            while let Ok(request) = requests.recv() {
                pollster::block_on(dispatch(&rpc_conn, &rpc_shared, request));
            }
        });
        if let Err(err) = calls.object_server().at(AGENT_PATH, Agent { shared: shared.clone() }).await {
            tracing::warn!("could not serve the Bluetooth agent: {err}");
        }
        sync(&calls, &shared).await;
        while let Some(message) = stream.next().await {
            let Ok(message) = message else { continue };
            match owner_changed(&message) {
                Some(Some(_)) => sync(&calls, &shared).await,
                Some(None) => {
                    tracing::info!("bluetooth: org.bluez left the bus");
                    shared.update(|i| {
                        i.owner = None;
                        i.model = Model::default();
                        i.pending.clear();
                    });
                }
                None => apply_signal(&shared, &message),
            }
        }
    });
}

async fn sync(connection: &Connection, shared: &Shared) {
    let owner = connection
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &(SERVICE,))
        .await
        .ok()
        .and_then(|r| r.body().deserialize::<String>().ok());
    let reply = match &owner {
        Some(_) => connection.call_method(Some(SERVICE), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).await.ok(),
        None => None,
    };
    let objects: Option<HashMap<OwnedObjectPath, Interfaces>> = reply.and_then(|r| r.body().deserialize().ok());
    let (Some(owner), Some(objects)) = (owner, objects) else {
        tracing::info!("bluetooth: org.bluez is not on the system bus");
        shared.update(|i| {
            i.ready = true;
            i.owner = None;
        });
        return;
    };
    let objects: HashMap<String, Interfaces> = objects.into_iter().map(|(p, i)| (p.to_string(), i)).collect();
    shared.update(|i| {
        i.ready = true;
        i.owner = Some(owner);
        i.model = Model::from_managed(&objects);
        i.rfkill = read_rfkill(Path::new(RFKILL_SYSFS));
    });
    register_agent(connection).await;
}

async fn register_agent(connection: &Connection) {
    let agent = zbus::zvariant::ObjectPath::from_static_str_unchecked(AGENT_PATH);
    let manager = Some("org.bluez.AgentManager1");
    // AlreadyExists after a resync on the same bluetoothd is expected.
    if let Err(err) = connection.call_method(Some(SERVICE), "/org/bluez", manager, "RegisterAgent", &(&agent, "NoInputNoOutput")).await {
        tracing::debug!("bluetooth: RegisterAgent: {err}");
    }
}

/// `Some(new owner)` for org.bluez's NameOwnerChanged; `Some(None)` when it left.
fn owner_changed(message: &Message) -> Option<Option<String>> {
    let header = message.header();
    if header.interface().map(|i| i.as_str()) != Some("org.freedesktop.DBus") || header.member().map(|m| m.as_str()) != Some("NameOwnerChanged") {
        return None;
    }
    let (name, _, new): (String, String, String) = message.body().deserialize().ok()?;
    (name == SERVICE).then(|| (!new.is_empty()).then_some(new))
}

fn apply_signal(shared: &Shared, message: &Message) {
    let header = message.header();
    let sender = header.sender().map(|s| s.to_string());
    if sender.is_none() || shared.read(|i| i.owner.clone()) != sender {
        return;
    }
    let (Some(interface), Some(member)) = (header.interface(), header.member()) else { return };
    let path = header.path().map(|p| p.to_string()).unwrap_or_default();
    match (interface.as_str(), member.as_str()) {
        ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
            let Ok((iface, changed, invalidated)) = message.body().deserialize::<(String, Props, Vec<String>)>() else { return };
            shared.update(|i| {
                i.model.properties_changed(&path, &iface, &changed, &invalidated);
                // Covers a missing /dev/rfkill: BlueZ's PowerState moves with every block change.
                if iface == ADAPTER {
                    i.rfkill = read_rfkill(Path::new(RFKILL_SYSFS));
                }
            });
        }
        ("org.freedesktop.DBus.ObjectManager", "InterfacesAdded") => {
            let Ok((object, interfaces)) = message.body().deserialize::<(OwnedObjectPath, Interfaces)>() else { return };
            shared.update(|i| i.model.interfaces_added(object.as_str(), &interfaces));
        }
        ("org.freedesktop.DBus.ObjectManager", "InterfacesRemoved") => {
            let Ok((object, names)) = message.body().deserialize::<(OwnedObjectPath, Vec<String>)>() else { return };
            shared.update(|i| i.model.interfaces_removed(object.as_str(), &names));
        }
        _ => {}
    }
}

/// `/dev/rfkill` yields one event per switch on open, then one per change.
fn watch_rfkill(shared: Arc<Shared>) {
    let root = Path::new(RFKILL_SYSFS);
    shared.update(|i| i.rfkill = read_rfkill(root));
    let mut file = match std::fs::File::open("/dev/rfkill") {
        Ok(file) => file,
        Err(err) => {
            tracing::info!("bluetooth: /dev/rfkill unreadable ({err}); rfkill follows BlueZ's PowerState only");
            return;
        }
    };
    let mut event = [0u8; 64];
    loop {
        match file.read(&mut event) {
            Ok(n) if n >= 8 => {
                if matches!(event[4], RFKILL_TYPE_ALL | RFKILL_TYPE_BLUETOOTH) {
                    shared.update(|i| i.rfkill = read_rfkill(root));
                }
            }
            Ok(_) => return,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => {
                tracing::warn!("bluetooth: reading /dev/rfkill failed: {err}");
                return;
            }
        }
    }
}

/// Clears the soft block on every Bluetooth switch: `struct rfkill_event` (8 bytes, v1).
fn rfkill_unblock() -> std::io::Result<()> {
    use std::io::Write;
    let event = rfkill_unblock_event();
    std::fs::OpenOptions::new().write(true).open("/dev/rfkill")?.write_all(&event)
}

fn rfkill_unblock_event() -> [u8; 8] {
    let mut event = [0u8; 8];
    event[4] = RFKILL_TYPE_BLUETOOTH;
    event[5] = RFKILL_OP_CHANGE_ALL;
    event
}

async fn set_property(connection: &Connection, path: &str, interface: &str, name: &str, value: bool) -> zbus::Result<()> {
    connection
        .call_method(Some(SERVICE), path, Some("org.freedesktop.DBus.Properties"), "Set", &(interface, name, Value::from(value)))
        .await
        .map(|_| ())
}

async fn call(connection: &Connection, path: &str, interface: &str, method: &str) -> zbus::Result<()> {
    connection.call_method(Some(SERVICE), path, Some(interface), method, &()).await.map(|_| ())
}

async fn dispatch(connection: &Connection, shared: &Arc<Shared>, request: BtRequest) {
    let adapter = shared.read(|i| i.model.adapter().map(|a| a.path.clone()));
    let result = match &request {
        BtRequest::SetPowered(on) => {
            let rfkill = shared.read(|i| i.rfkill);
            let outcome = match (power_plan(*on, rfkill), &adapter) {
                (PowerPlan::Refuse, _) => {
                    tracing::info!("bluetooth: hard-blocked by rfkill; not powering on");
                    Ok(())
                }
                (PowerPlan::Unblock, _) => {
                    shared.update(|i| i.power_after_unblock = true);
                    rfkill_unblock().map_err(|e| zbus::Error::Failure(format!("rfkill unblock: {e}")))
                }
                (PowerPlan::Set, Some(path)) => set_property(connection, path, ADAPTER, "Powered", *on).await,
                (PowerPlan::Set, None) => Ok(()),
            };
            match &outcome {
                // The compositor flipped the switch ahead of BlueZ; send the real state back.
                Err(_) => shared.update(|i| {
                    i.power_after_unblock = false;
                    i.last = None;
                }),
                Ok(()) => republish_after(shared, POWER_SETTLE),
            }
            outcome
        }
        BtRequest::StartDiscovery => {
            shared.update(|i| i.discovery_wanted = true);
            let powered = shared.read(|i| i.model.adapter().is_some_and(|a| a.powered));
            match &adapter {
                Some(path) if powered => match call(connection, path, ADAPTER, "StartDiscovery").await {
                    // Reopening the panel before the stop landed: our session is still running.
                    Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == "org.bluez.Error.InProgress" => Ok(()),
                    other => other,
                },
                _ => Ok(()),
            }
        }
        BtRequest::StopDiscovery => {
            shared.update(|i| i.discovery_wanted = false);
            match &adapter {
                // Fails with "No discovery started" when we never started one; harmless.
                Some(path) => call(connection, path, ADAPTER, "StopDiscovery").await.or(Ok(())),
                None => Ok(()),
            }
        }
        BtRequest::Connect(path) => {
            start_op(connection, shared, path, Some(Pending::Connecting), "Connect");
            Ok(())
        }
        BtRequest::Pair(path) => {
            start_op(connection, shared, path, Some(Pending::Pairing), "Pair");
            Ok(())
        }
        BtRequest::Disconnect(path) => {
            start_op(connection, shared, path, None, "Disconnect");
            Ok(())
        }
        BtRequest::CancelPairing(path) => call(connection, path, DEVICE, "CancelPairing").await,
    };
    if let Err(err) = result {
        tracing::warn!("bluetooth: {request:?} failed: {err}");
    }
}

/// How long BlueZ gets to act on an accepted power change before the real state is resent.
const POWER_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);
/// How long a connect BlueZ called "in progress" may stay pending without the device connecting.
const CONNECT_PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// Resends the real state after `delay`, undoing an optimistic switch that BlueZ ignored.
fn republish_after(shared: &Arc<Shared>, delay: std::time::Duration) {
    let shared = shared.clone();
    let _ = std::thread::Builder::new().name("spatil-bluetooth-settle".into()).spawn(move || {
        std::thread::sleep(delay);
        shared.update(|i| i.last = None);
    });
}

/// Device calls can take seconds (Pair up to BlueZ's timeout), so each gets its own thread.
fn start_op(connection: &Connection, shared: &Arc<Shared>, path: &str, pending: Option<Pending>, method: &'static str) {
    if let Some(pending) = pending {
        let mut fresh = false;
        shared.update(|i| {
            if !i.pending.contains_key(path) {
                i.pending.insert(path.to_string(), pending);
                fresh = true;
            }
        });
        if !fresh {
            return;
        }
    }
    let (op_connection, op_shared, op_path) = (connection.clone(), shared.clone(), path.to_string());
    let spawned = std::thread::Builder::new().name("spatil-bluetooth-op".into()).spawn(move || {
        let (connection, shared, path) = (op_connection, op_shared, op_path);
        pollster::block_on(async {
            let mut result = call(&connection, &path, DEVICE, method).await;
            if method == "Connect"
                && matches!(&result, Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == "org.bluez.Error.InProgress")
            {
                // Stay "Connecting…" until Device1.Connected flips (see `update`), or give up.
                std::thread::sleep(CONNECT_PATIENCE);
                shared.update(|i| {
                    i.pending.remove(&path);
                });
                return;
            }
            if let Err(zbus::Error::MethodError(name, _, _)) = &result
                && benign(method, name.as_str())
            {
                result = Ok(());
            }
            if method == "Pair" && result.is_ok() {
                result = set_property(&connection, &path, DEVICE, "Trusted", true).await;
            }
            let label = shared.label(&path);
            let mut explained = false;
            shared.update(|i| {
                i.pending.remove(&path);
                explained = i.code_rejected.remove(&path);
            });
            if let Err(err) = result {
                tracing::warn!("bluetooth: {method} {label} failed: {err}");
                if let Some(note) = failure_note(method, &label).filter(|_| !explained) {
                    let _ = shared.events.send(BtEvent::Failed(note));
                }
            }
        });
    });
    if let Err(err) = spawned {
        tracing::warn!("could not start a Bluetooth operation thread: {err}");
        shared.update(|i| {
            i.pending.remove(path);
        });
    }
}

/// Errors that mean the device already is where the request wanted it.
fn benign(method: &str, error: &str) -> bool {
    matches!(
        (method, error),
        ("Pair", "org.bluez.Error.AlreadyExists") | ("Connect", "org.bluez.Error.AlreadyConnected")
    )
}

fn failure_note(method: &str, name: &str) -> Option<String> {
    match method {
        "Connect" => Some(format!("Couldn't connect to {name}")),
        "Pair" => Some(format!("Couldn't pair with {name}")),
        _ => None,
    }
}

// ---- Agent ----

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}

struct Agent {
    shared: Arc<Shared>,
}

impl Agent {
    fn code_needed(&self, device: &OwnedObjectPath) -> AgentError {
        let label = self.shared.label(device.as_str());
        self.shared.update(|i| {
            if i.pending.contains_key(device.as_str()) {
                i.code_rejected.insert(device.to_string());
            }
        });
        tracing::info!("bluetooth: {label} asked for a pairing code; rejected");
        let _ = self.shared.events.send(BtEvent::CodeNeeded(label));
        AgentError::Rejected("pairing with a code is not supported".into())
    }

    /// Only a device the user is connecting or pairing from the panel is let through.
    fn authorize(&self, device: &OwnedObjectPath) -> Result<(), AgentError> {
        if self.shared.read(|i| i.pending.contains_key(device.as_str())) {
            Ok(())
        } else {
            Err(AgentError::Rejected("not requested from Spatil".into()))
        }
    }
}

#[interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {
        tracing::info!("bluetooth: BlueZ released the agent");
    }

    fn request_pin_code(&self, device: OwnedObjectPath) -> Result<String, AgentError> {
        Err(self.code_needed(&device))
    }

    fn display_pin_code(&self, device: OwnedObjectPath, _pincode: String) -> Result<(), AgentError> {
        Err(self.code_needed(&device))
    }

    fn request_passkey(&self, device: OwnedObjectPath) -> Result<u32, AgentError> {
        Err(self.code_needed(&device))
    }

    // BlueZ ignores this method's reply, so the pairing is cancelled explicitly.
    fn display_passkey(&self, device: OwnedObjectPath, _passkey: u32, _entered: u16) {
        let _ = self.code_needed(&device);
        let _ = self.shared.requests.send(BtRequest::CancelPairing(device.to_string()));
    }

    fn request_confirmation(&self, device: OwnedObjectPath, _passkey: u32) -> Result<(), AgentError> {
        Err(self.code_needed(&device))
    }

    fn request_authorization(&self, device: OwnedObjectPath) -> Result<(), AgentError> {
        self.authorize(&device)
    }

    fn authorize_service(&self, device: OwnedObjectPath, _uuid: String) -> Result<(), AgentError> {
        self.authorize(&device)
    }

    fn cancel(&self) {
        tracing::info!("bluetooth: BlueZ cancelled an agent request");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v<'a>(value: impl Into<Value<'a>>) -> OwnedValue {
        value.into().try_to_owned().unwrap()
    }

    fn props(pairs: Vec<(&str, OwnedValue)>) -> Props {
        pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }

    fn device_props(address: &str, name: Option<&str>, icon: Option<&str>, paired: bool, connected: bool) -> Props {
        let mut p = props(vec![("Address", v(address)), ("Paired", v(paired)), ("Connected", v(connected)), ("Trusted", v(paired))]);
        if let Some(name) = name {
            p.insert("Name".into(), v(name));
            p.insert("Alias".into(), v(name));
        } else {
            p.insert("Alias".into(), v(address.replace(':', "-")));
        }
        if let Some(icon) = icon {
            p.insert("Icon".into(), v(icon));
        }
        p
    }

    fn adapter_props(powered: bool, discovering: bool) -> Interfaces {
        HashMap::from([(
            ADAPTER.to_string(),
            props(vec![("Powered", v(powered)), ("Discovering", v(discovering)), ("PowerState", v(if powered { "on" } else { "off" }))]),
        )])
    }

    /// The design's four devices, plus an unnamed beacon and one on another adapter.
    fn fixture() -> Model {
        let dev = |p: Props| HashMap::from([(DEVICE.to_string(), p)]);
        let mut headphones = dev(device_props("AA:00:00:00:00:01", Some("Headphones"), Some("audio-headset"), true, true));
        headphones.insert(BATTERY.to_string(), props(vec![("Percentage", v(80u8))]));
        let mut keyboard = dev(device_props("AA:00:00:00:00:02", Some("Keyboard"), Some("input-keyboard"), true, true));
        keyboard.insert(BATTERY.to_string(), props(vec![("Percentage", v(45u8))]));
        let objects: HashMap<String, Interfaces> = HashMap::from([
            ("/org/bluez".to_string(), HashMap::from([("org.bluez.AgentManager1".to_string(), Props::new())])),
            ("/org/bluez/hci0".to_string(), adapter_props(true, true)),
            ("/org/bluez/hci0/dev_AA_00_00_00_00_01".to_string(), headphones),
            ("/org/bluez/hci0/dev_AA_00_00_00_00_02".to_string(), keyboard),
            ("/org/bluez/hci0/dev_AA_00_00_00_00_03".to_string(), dev(device_props("AA:00:00:00:00:03", Some("Kitchen speaker"), Some("audio-card"), true, false))),
            ("/org/bluez/hci0/dev_AA_00_00_00_00_04".to_string(), dev(device_props("AA:00:00:00:00:04", Some("Phone"), Some("phone"), false, false))),
            ("/org/bluez/hci0/dev_AA_00_00_00_00_05".to_string(), dev(device_props("AA:00:00:00:00:05", None, None, false, false))),
            ("/org/bluez/hci1".to_string(), adapter_props(false, false)),
            ("/org/bluez/hci1/dev_BB_00_00_00_00_01".to_string(), dev(device_props("BB:00:00:00:00:01", Some("Elsewhere"), None, true, true))),
        ]);
        Model::from_managed(&objects)
    }

    fn state(model: &Model) -> BluezState {
        model.snapshot(Rfkill { present: true, ..Rfkill::default() }, &BTreeMap::new()).unwrap()
    }

    fn names(devices: Vec<&Device>) -> Vec<String> {
        devices.into_iter().map(Device::label).collect()
    }

    const HEADPHONES: &str = "/org/bluez/hci0/dev_AA_00_00_00_00_01";

    #[test]
    fn devices_fall_into_connected_paired_and_nearby() {
        let s = state(&fixture());
        assert_eq!(names(s.group(Group::Connected)), ["Headphones", "Keyboard"]);
        assert_eq!(names(s.group(Group::Paired)), ["Kitchen speaker"]);
        assert_eq!(names(s.group(Group::Nearby)), ["Phone"], "unnamed devices and other adapters stay out");
        assert_eq!(s.devices.len(), 4);
        assert!(s.searching());
    }

    #[test]
    fn battery_and_playing_sound_make_the_connected_detail() {
        let s = state(&fixture());
        let playing = HashSet::from(["aa:00:00:00:00:01".to_string()]);
        let detail = |label: &str| s.devices.iter().find(|d| d.label() == label).unwrap().detail(&playing);
        assert_eq!(detail("Headphones"), "Battery 80% · playing sound");
        assert_eq!(detail("Keyboard"), "Battery 45%");
        assert_eq!(detail("Kitchen speaker"), "Not connected");
        assert_eq!(detail("Phone"), "Not paired");
        let bare = Device { connected: true, paired: true, address: "X".into(), ..Device::default() };
        assert_eq!(bare.detail(&HashSet::new()), "Connected");
        assert_eq!(bare.detail(&HashSet::from(["x".to_string()])), "Connected · playing sound");
    }

    #[test]
    fn battery_follows_its_own_interface() {
        let mut model = fixture();
        model.properties_changed(HEADPHONES, BATTERY, &props(vec![("Percentage", v(79u8))]), &[]);
        assert_eq!(state(&model).devices[0].battery, Some(79));
        model.interfaces_removed(HEADPHONES, &[BATTERY.to_string()]);
        assert_eq!(state(&model).devices[0].battery, None);
        assert_eq!(state(&model).devices[0].detail(&HashSet::new()), "Connected");
    }

    #[test]
    fn icons_map_onto_the_design_set() {
        assert_eq!(DeviceIcon::from_bluez(Some("audio-headphones")), DeviceIcon::Headphones);
        assert_eq!(DeviceIcon::from_bluez(Some("audio-headset")), DeviceIcon::Headphones);
        assert_eq!(DeviceIcon::from_bluez(Some("input-keyboard")), DeviceIcon::Keyboard);
        assert_eq!(DeviceIcon::from_bluez(Some("audio-card")), DeviceIcon::Speaker);
        assert_eq!(DeviceIcon::from_bluez(Some("audio-speakers")), DeviceIcon::Speaker);
        assert_eq!(DeviceIcon::from_bluez(Some("phone")), DeviceIcon::Phone);
        assert_eq!(DeviceIcon::from_bluez(Some("input-mouse")), DeviceIcon::Generic);
        assert_eq!(DeviceIcon::from_bluez(None), DeviceIcon::Generic);
        let s = state(&fixture());
        let icons: Vec<&str> = s.devices.iter().map(|d| d.icon().name()).collect();
        assert_eq!(icons, ["bt-headphones", "bt-keyboard", "bt-speaker", "bt-phone"]);
    }

    #[test]
    fn signals_move_devices_between_groups() {
        let mut model = fixture();
        model.properties_changed(HEADPHONES, DEVICE, &props(vec![("Connected", v(false))]), &[]);
        let s = state(&model);
        assert_eq!(names(s.group(Group::Paired)), ["Headphones", "Kitchen speaker"]);
        let phone = "/org/bluez/hci0/dev_AA_00_00_00_00_04";
        model.properties_changed(phone, DEVICE, &props(vec![("Paired", v(true))]), &[]);
        assert!(state(&model).group(Group::Nearby).is_empty());
        model.interfaces_removed(phone, &[DEVICE.to_string()]);
        assert_eq!(state(&model).devices.len(), 3);
        let added = HashMap::from([(DEVICE.to_string(), device_props("AA:00:00:00:00:09", Some("Watch"), None, false, false))]);
        model.interfaces_added("/org/bluez/hci0/dev_AA_00_00_00_00_09", &added);
        assert_eq!(names(state(&model).group(Group::Nearby)), ["Watch"]);
    }

    #[test]
    fn pending_operations_relabel_and_lock_the_button() {
        let model = fixture();
        let speaker = "/org/bluez/hci0/dev_AA_00_00_00_00_03";
        let phone = "/org/bluez/hci0/dev_AA_00_00_00_00_04";
        let pending = BTreeMap::from([
            (speaker.to_string(), Pending::Connecting),
            (phone.to_string(), Pending::Pairing),
            ("/org/bluez/hci0/dev_gone".to_string(), Pending::Pairing),
        ]);
        let s = model.snapshot(Rfkill::default(), &pending).unwrap();
        assert_eq!(s.pending.len(), 2, "pending for vanished devices is dropped");
        let action = |label: &str| s.action(s.devices.iter().find(|d| d.label() == label).unwrap());
        assert_eq!(action("Kitchen speaker"), ("Connecting…", false));
        assert_eq!(action("Phone"), ("Pairing…", false));
        assert_eq!(action("Headphones"), ("Disconnect", true));
    }

    #[test]
    fn the_overview_detail_names_the_first_connected_device() {
        let mut model = fixture();
        assert_eq!(overview_detail(Some(&state(&model))), "Headphones");
        for path in [HEADPHONES, "/org/bluez/hci0/dev_AA_00_00_00_00_02"] {
            model.properties_changed(path, DEVICE, &props(vec![("Connected", v(false))]), &[]);
        }
        assert_eq!(overview_detail(Some(&state(&model))), "On");
        model.properties_changed("/org/bluez/hci0", ADAPTER, &props(vec![("Powered", v(false))]), &[]);
        assert_eq!(overview_detail(Some(&state(&model))), "Off");
        assert_eq!(overview_detail(None), "Unavailable");
    }

    #[test]
    fn no_adapter_is_absent() {
        let mut model = fixture();
        model.interfaces_removed("/org/bluez/hci0", &[ADAPTER.to_string()]);
        model.interfaces_removed("/org/bluez/hci1", &[ADAPTER.to_string()]);
        assert_eq!(model.snapshot(Rfkill::default(), &BTreeMap::new()), None);
        assert_eq!(Model::default().snapshot(Rfkill::default(), &BTreeMap::new()), None);
    }

    #[test]
    fn rfkill_blocks_drive_the_switch() {
        let s = state(&fixture());
        assert_eq!(s.switch(), Switch::On);
        let soft = BluezState { rfkill: Rfkill { present: true, soft: true, hard: false }, ..s.clone() };
        assert_eq!((soft.switch(), soft.overview_detail().as_str()), (Switch::Off, "Off"));
        let hard = BluezState { rfkill: Rfkill { present: true, soft: false, hard: true }, ..s };
        assert_eq!((hard.switch(), hard.overview_detail().as_str()), (Switch::Disabled, "Off"));
    }

    #[test]
    fn power_requests_unblock_first_and_refuse_a_hard_block() {
        let none = Rfkill::default();
        let soft = Rfkill { present: true, soft: true, hard: false };
        let hard = Rfkill { present: true, soft: true, hard: true };
        assert_eq!(power_plan(true, none), PowerPlan::Set);
        assert_eq!(power_plan(true, soft), PowerPlan::Unblock);
        assert_eq!(power_plan(true, hard), PowerPlan::Refuse);
        assert_eq!(power_plan(false, soft), PowerPlan::Set);
        let blocked = Adapter { power_state: Some("off-blocked".into()), ..Adapter::default() };
        let off = Adapter { power_state: Some("off".into()), ..Adapter::default() };
        assert!(!ready_after_unblock(Some(&blocked), none), "wait for BlueZ to see the unblock");
        assert!(ready_after_unblock(Some(&off), none));
        assert!(!ready_after_unblock(Some(&off), soft));
        assert!(!ready_after_unblock(None, none));
        assert_eq!(rfkill_unblock_event(), [0, 0, 0, 0, RFKILL_TYPE_BLUETOOTH, RFKILL_OP_CHANGE_ALL, 0, 0]);
    }

    #[test]
    fn rfkill_parses_bluetooth_entries_only() {
        let root = std::env::temp_dir().join(format!("spatil-rfkill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let entry = |name: &str, kind: &str, soft: &str, hard: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for (file, value) in [("type", kind), ("soft", soft), ("hard", hard)] {
                std::fs::write(dir.join(file), format!("{value}\n")).unwrap();
            }
        };
        assert_eq!(read_rfkill(&root), Rfkill::default(), "a missing tree is no switch");
        entry("rfkill0", "bluetooth", "0", "0");
        entry("rfkill1", "wlan", "1", "1");
        assert_eq!(read_rfkill(&root), Rfkill { present: true, soft: false, hard: false });
        entry("rfkill2", "bluetooth", "1", "0");
        assert_eq!(read_rfkill(&root), Rfkill { present: true, soft: true, hard: false });
        entry("rfkill0", "bluetooth", "0", "1");
        assert_eq!(read_rfkill(&root), Rfkill { present: true, soft: true, hard: true });
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn adapter_signals_update_power_and_discovery() {
        let mut model = fixture();
        let changed = props(vec![("Discovering", v(false)), ("PowerState", v("off-blocked")), ("Powered", v(false))]);
        model.properties_changed("/org/bluez/hci0", ADAPTER, &changed, &[]);
        let a = model.adapter().unwrap();
        assert_eq!((a.powered, a.discovering, a.power_state.as_deref()), (false, false, Some("off-blocked")));
        assert_eq!(a.path, "/org/bluez/hci0", "the first adapter by path is the one shown");
    }

    #[test]
    fn nearby_keeps_the_five_strongest() {
        let mut model = fixture();
        let rssi = [Some(-40i16), Some(-90), None, Some(-60), Some(-70), Some(-50), Some(-80)];
        for (n, r) in rssi.iter().enumerate() {
            let path = format!("/org/bluez/hci0/dev_CC_{n}");
            let mut p = device_props(&format!("CC:00:00:00:00:0{n}"), Some(&format!("Near {n}")), None, false, false);
            if let Some(r) = r {
                p.insert("RSSI".into(), v(*r));
            }
            model.interfaces_added(&path, &HashMap::from([(DEVICE.to_string(), p)]));
        }
        // The fixture's Phone has no RSSI either, so it and "Near 2" fall to the end.
        let s = state(&model);
        assert_eq!(names(s.group(Group::Nearby)), ["Near 0", "Near 3", "Near 4", "Near 5", "Near 6"]);
        assert!(s.devices.iter().all(|d| d.rssi.is_none()));
        assert_eq!(names(s.group(Group::Connected)).len(), 2, "the cap is Nearby's only");
        model.properties_changed("/org/bluez/hci0/dev_CC_2", DEVICE, &props(vec![("RSSI", v(-30i16))]), &[]);
        assert_eq!(names(state(&model).group(Group::Nearby)), ["Near 0", "Near 2", "Near 3", "Near 4", "Near 5"]);
        let before = state(&model);
        model.properties_changed("/org/bluez/hci0/dev_CC_0", DEVICE, &props(vec![("RSSI", v(-41i16))]), &[]);
        assert_eq!(state(&model), before, "RSSI jitter inside the top five publishes nothing");
        model.properties_changed("/org/bluez/hci0/dev_CC_2", DEVICE, &Props::new(), &["RSSI".to_string()]);
        assert!(!names(state(&model).group(Group::Nearby)).contains(&"Near 2".to_string()));
    }

    #[test]
    fn failures_read_as_placeholder_notes() {
        assert_eq!(failure_note("Connect", "Headphones").as_deref(), Some("Couldn't connect to Headphones"));
        assert_eq!(failure_note("Pair", "Phone").as_deref(), Some("Couldn't pair with Phone"));
        assert_eq!(failure_note("Disconnect", "Phone"), None);
        assert!(benign("Pair", "org.bluez.Error.AlreadyExists"));
        assert!(benign("Connect", "org.bluez.Error.AlreadyConnected"));
        assert!(!benign("Connect", "org.bluez.Error.InProgress"), "stays pending instead");
        assert!(!benign("Connect", "org.bluez.Error.Failed"));
        assert!(!benign("Pair", "org.bluez.Error.AuthenticationFailed"));
    }

    #[test]
    fn alias_wins_over_name_and_unnamed_devices_use_their_address() {
        let mut p = device_props("AA:00:00:00:00:07", Some("WH-1000XM4"), None, true, false);
        p.insert("Alias".into(), v("My headphones"));
        assert_eq!(Device::from_props("/d", &p).label(), "My headphones");
        let paired_unnamed = Device::from_props("/d", &device_props("AA:00:00:00:00:08", None, None, true, false));
        assert_eq!((paired_unnamed.group(), paired_unnamed.label().as_str()), (Some(Group::Paired), "AA-00-00-00-00-08"));
    }
}
