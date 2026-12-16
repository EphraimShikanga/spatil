//! power-profiles-daemon's modes and UPower's battery health, plus the Power panel's battery lines.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Receiver;

use calloop::channel::Sender;
use futures_util::stream::{self, StreamExt};
use zbus::message::Type as MessageType;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream};

const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// Newer daemons (and tuned-ppd) own the UPower name; older ones only the hadess one. Each
/// interface is named like its bus name.
const DAEMONS: [(&str, &str); 2] = [
    ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];
const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const UPOWER_DEVICE: &str = "org.freedesktop.UPower.Device";
const TYPE_BATTERY: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    PowerSaver,
    Balanced,
    Performance,
}

impl Profile {
    /// Same order as the panel's segments (`demo::PowerMode::ALL`).
    pub const ALL: [Self; 3] = [Self::PowerSaver, Self::Balanced, Self::Performance];

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "power-saver" => Some(Self::PowerSaver),
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(1)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Profiles {
    /// No daemon on the bus: the Power mode section is omitted.
    Absent,
    Present {
        active: Option<Profile>,
        /// Indexed like `Profile::ALL`; a segment whose profile is missing is drawn disabled.
        available: [bool; 3],
    },
}

impl Profiles {
    pub fn from_properties(props: &HashMap<String, OwnedValue>) -> Self {
        let active = props.get("ActiveProfile").and_then(|v| v.downcast_ref::<String>().ok()).and_then(|s| Profile::from_name(&s));
        let names = props.get("Profiles").map(|v| profile_names(v)).unwrap_or_default();
        Self::Present { active, available: availability(&names) }
    }

    pub fn can_set(&self, profile: Profile) -> bool {
        matches!(self, Self::Present { available, .. } if available[profile.index()])
    }
}

/// The `Profile` key of each entry in ppd's `Profiles` (aa{sv}).
pub fn profile_names(value: &Value<'_>) -> Vec<String> {
    let Value::Array(entries) = value else { return Vec::new() };
    entries
        .iter()
        .filter_map(|entry| {
            let Value::Dict(dict) = entry else { return None };
            dict.iter().find(|(k, _)| matches!(k, Value::Str(k) if k.as_str() == "Profile")).and_then(|(_, v)| match v {
                Value::Value(inner) => match inner.as_ref() {
                    Value::Str(s) => Some(s.to_string()),
                    _ => None,
                },
                Value::Str(s) => Some(s.to_string()),
                _ => None,
            })
        })
        .collect()
}

pub fn availability(names: &[String]) -> [bool; 3] {
    Profile::ALL.map(|p| names.iter().any(|n| n == p.name()))
}

// ---- Battery lines ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charge {
    Unknown,
    Charging,
    Discharging,
    Full,
    /// UPower's pending-charge/pending-discharge: plugged in, held by a charge threshold.
    Pending,
}

impl Charge {
    pub fn from_upower(state: u32) -> Self {
        match state {
            1 => Self::Charging,
            2 | 3 => Self::Discharging,
            4 => Self::Full,
            5 | 6 => Self::Pending,
            _ => Self::Unknown,
        }
    }
}

/// "4 h 10 min", "1 h 05 min", "45 min"; nothing for an unknown (zero or negative) time.
pub fn duration(seconds: i64) -> Option<String> {
    if seconds <= 0 {
        return None;
    }
    let minutes = ((seconds + 30) / 60).max(1);
    let (h, m) = (minutes / 60, minutes % 60);
    Some(if h > 0 { format!("{h} h {m:02} min") } else { format!("{m} min") })
}

/// The headline beside the ring; "Calculating…" while UPower has no estimate.
pub fn headline(charge: Charge, seconds: i64) -> String {
    let estimate = match charge {
        Charge::Full => return "Fully charged".to_string(),
        Charge::Pending => return "Not charging".to_string(),
        Charge::Discharging => duration(seconds).map(|d| format!("{d} left")),
        Charge::Charging => duration(seconds).map(|d| format!("{d} until full")),
        Charge::Unknown => None,
    };
    estimate.unwrap_or_else(|| "Calculating…".to_string())
}

/// The line under the headline: "On battery · health 94%", "Charging · health 94%".
pub fn detail(charge: Charge, health: Option<f64>) -> String {
    let state = match charge {
        Charge::Discharging | Charge::Unknown => "On battery",
        Charge::Charging => "Charging",
        Charge::Full | Charge::Pending => "Plugged in",
    };
    match health {
        Some(h) => format!("{state} · health {}%", h.round() as i64),
        None => state.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BatteryDevice {
    pub kind: u32,
    pub power_supply: bool,
    pub capacity: f64,
    pub energy_full_design: f64,
}

impl BatteryDevice {
    pub fn from_properties(props: &HashMap<String, OwnedValue>) -> Self {
        let num = |k: &str| props.get(k).and_then(|v| v.downcast_ref::<f64>().ok()).unwrap_or(0.0);
        Self {
            kind: props.get("Type").and_then(|v| v.downcast_ref::<u32>().ok()).unwrap_or(0),
            power_supply: props.get("PowerSupply").and_then(|v| v.downcast_ref::<bool>().ok()).unwrap_or(false),
            capacity: num("Capacity"),
            energy_full_design: num("EnergyFullDesign"),
        }
    }

    pub fn is_system_battery(&self) -> bool {
        self.kind == TYPE_BATTERY && self.power_supply
    }
}

/// Health of the system batteries (Capacity, weighted by design energy); `None` if unreported.
pub fn health(devices: &[BatteryDevice]) -> Option<f64> {
    let known: Vec<_> = devices.iter().filter(|d| d.is_system_battery() && d.capacity > 0.0).collect();
    if known.is_empty() {
        return None;
    }
    let weight: f64 = known.iter().map(|d| d.energy_full_design.max(0.0)).sum();
    let h = if weight > 0.0 {
        known.iter().map(|d| d.capacity * d.energy_full_design.max(0.0)).sum::<f64>() / weight
    } else {
        known.iter().map(|d| d.capacity).sum::<f64>() / known.len() as f64
    };
    Some(h.clamp(0.0, 100.0))
}

// ---- Worker ----

#[derive(Debug, Clone, PartialEq)]
pub enum PowerRequest {
    SetProfile(Profile),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PowerEvent {
    Profiles(Profiles),
    Health(Option<f64>),
}

pub fn spawn(events: Sender<PowerEvent>) -> Option<std::sync::mpsc::Sender<PowerRequest>> {
    let (requests, incoming) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("spatil-power-profiles".into())
        .spawn(move || run(events, incoming))
        .map_err(|err| tracing::warn!("could not start the power profiles thread: {err}"))
        .ok()?;
    Some(requests)
}

fn run(events: Sender<PowerEvent>, requests: Receiver<PowerRequest>) {
    pollster::block_on(async move {
        let connection = match Connection::system().await {
            Ok(connection) => connection,
            Err(err) => {
                tracing::info!("no system bus ({err}); power modes and battery health are unavailable");
                let _ = events.send(PowerEvent::Profiles(Profiles::Absent));
                let _ = events.send(PowerEvent::Health(None));
                return;
            }
        };
        // Signals arrive on `connection`, calls go out on `calls`: a re-read never waits behind
        // an unread signal queue.
        let calls = Connection::system().await.unwrap_or_else(|_| connection.clone());
        let rpc_conn = calls.clone();
        let rpc_events = events.clone();
        let _ = std::thread::Builder::new().name("spatil-power-profiles-rpc".into()).spawn(move || {
            while let Ok(request) = requests.recv() {
                pollster::block_on(dispatch(&rpc_conn, request, &rpc_events));
            }
        });
        futures_util::future::join(watch_profiles(&connection, &calls, &events), watch_health(&connection, &calls, &events)).await;
    });
}

/// How long the daemon gets to apply an accepted profile before its state is re-read.
const PROFILE_SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

/// On a refused set, or one the daemon accepted but did not apply, republishes the daemon's
/// state so an optimistic segment moves back.
async fn dispatch(connection: &Connection, request: PowerRequest, events: &Sender<PowerEvent>) {
    let PowerRequest::SetProfile(profile) = request;
    let Some((name, path, props)) = probe(connection).await else {
        tracing::info!("power: no power-profiles daemon; ignoring {}", profile.name());
        return;
    };
    let current = Profiles::from_properties(&props);
    if !current.can_set(profile) {
        tracing::info!("power: {} is not offered by {name}", profile.name());
        let _ = events.send(PowerEvent::Profiles(current));
        return;
    }
    let reply = connection
        .call_method(Some(name), path, Some(PROPERTIES), "Set", &(name, "ActiveProfile", Value::from(profile.name())))
        .await;
    match reply {
        Ok(_) => {
            tracing::info!("power: profile {}", profile.name());
            // tuned-ppd can fold two profiles into one, or a hold can pin one, without a signal.
            std::thread::sleep(PROFILE_SETTLE);
            if let Some(props) = get_all(connection, name, path, name).await {
                let now = Profiles::from_properties(&props);
                if !matches!(now, Profiles::Present { active: Some(p), .. } if p == profile) {
                    let _ = events.send(PowerEvent::Profiles(now));
                }
            }
        }
        Err(err) => {
            tracing::warn!("power: setting {} failed: {err}", profile.name());
            let _ = events.send(PowerEvent::Profiles(current));
        }
    }
}

async fn get_all(connection: &Connection, name: &str, path: &str, interface: &str) -> Option<HashMap<String, OwnedValue>> {
    let reply = connection.call_method(Some(name), path, Some(PROPERTIES), "GetAll", &(interface,)).await.ok()?;
    reply.body().deserialize().ok()
}

async fn probe(connection: &Connection) -> Option<(&'static str, &'static str, HashMap<String, OwnedValue>)> {
    for (name, path) in DAEMONS {
        if let Some(props) = get_all(connection, name, path, name).await {
            return Some((name, path, props));
        }
    }
    None
}

async fn signals(connection: &Connection, rules: Vec<MatchRule<'static>>) -> Vec<MessageStream> {
    let mut streams = Vec::new();
    for rule in rules {
        match MessageStream::for_match_rule(rule, connection, Some(1024)).await {
            Ok(stream) => streams.push(stream),
            Err(err) => tracing::warn!("power: cannot watch a signal: {err}"),
        }
    }
    streams
}

fn name_owner_rule(name: &'static str) -> Option<MatchRule<'static>> {
    MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|b| b.member("NameOwnerChanged"))
        .and_then(|b| b.arg(0, name))
        .map(|b| b.build())
        .ok()
}

fn properties_rule(interface: &'static str, path: &'static str) -> Option<MatchRule<'static>> {
    MatchRule::builder()
        .msg_type(MessageType::Signal)
        .path(path)
        .and_then(|b| b.interface(PROPERTIES))
        .and_then(|b| b.member("PropertiesChanged"))
        .and_then(|b| b.arg(0, interface))
        .map(|b| b.build())
        .ok()
}

async fn watch_profiles(connection: &Connection, calls: &Connection, events: &Sender<PowerEvent>) {
    let mut rules = Vec::new();
    for (name, path) in DAEMONS {
        rules.extend(properties_rule(name, path));
        rules.extend(name_owner_rule(name));
    }
    let mut changes = stream::select_all(signals(connection, rules).await);
    let mut last = None;
    loop {
        let profiles = match probe(calls).await {
            Some((_, _, props)) => Profiles::from_properties(&props),
            None => Profiles::Absent,
        };
        if last.as_ref() != Some(&profiles) {
            tracing::info!("power: profiles {profiles:?}");
            let _ = events.send(PowerEvent::Profiles(profiles.clone()));
            last = Some(profiles);
        }
        if changes.next().await.is_none() {
            break;
        }
    }
}

async fn batteries(connection: &Connection) -> HashMap<OwnedObjectPath, BatteryDevice> {
    let Ok(reply) = connection.call_method(Some(UPOWER), UPOWER_PATH, Some(UPOWER), "EnumerateDevices", &()).await else {
        return HashMap::new();
    };
    let paths: Vec<OwnedObjectPath> = reply.body().deserialize().unwrap_or_default();
    let mut found = HashMap::new();
    for path in paths {
        if let Some(props) = get_all(connection, UPOWER, path.as_str(), UPOWER_DEVICE).await {
            let device = BatteryDevice::from_properties(&props);
            if device.is_system_battery() {
                found.insert(path, device);
            }
        }
    }
    found
}

async fn watch_health(connection: &Connection, calls: &Connection, events: &Sender<PowerEvent>) {
    let device_rule = |member: &'static str| {
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .path(UPOWER_PATH)
            .and_then(|b| b.interface(UPOWER))
            .and_then(|b| b.member(member))
            .map(|b| b.build())
            .ok()
    };
    let changed = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .path_namespace("/org/freedesktop/UPower/devices")
        .and_then(|b| b.interface(PROPERTIES))
        .and_then(|b| b.member("PropertiesChanged"))
        .and_then(|b| b.arg(0, UPOWER_DEVICE))
        .map(|b| b.build())
        .ok();
    let rules = [device_rule("DeviceAdded"), device_rule("DeviceRemoved"), name_owner_rule(UPOWER), changed];
    let mut changes = stream::select_all(signals(connection, rules.into_iter().flatten().collect()).await);
    let mut last: Option<Option<f64>> = None;
    loop {
        let found = batteries(calls).await;
        let watched: HashSet<String> = found.keys().map(|p| p.to_string()).collect();
        let devices: Vec<_> = found.into_values().collect();
        let h = health(&devices).map(|h| (h * 10.0).round() / 10.0);
        if last != Some(h) {
            let _ = events.send(PowerEvent::Health(h));
            last = Some(h);
        }
        // DisplayDevice and line power change often; only the batteries and the device list matter.
        loop {
            let Some(message) = changes.next().await else { return };
            let Ok(message) = message else { continue };
            let header = message.header();
            let relevant = match header.member().map(|m| m.as_str()) {
                Some("PropertiesChanged") => header.path().is_some_and(|p| watched.contains(p.as_str())),
                _ => true,
            };
            if relevant {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profiles_value(names: &[&str]) -> OwnedValue {
        let entries: Vec<HashMap<String, Value<'_>>> = names
            .iter()
            .map(|n| HashMap::from([("Profile".to_string(), Value::from(*n)), ("Driver".to_string(), Value::from("tuned"))]))
            .collect();
        Value::from(entries).try_into().unwrap()
    }

    fn ppd(active: &str, names: &[&str]) -> HashMap<String, OwnedValue> {
        HashMap::from([
            ("ActiveProfile".to_string(), OwnedValue::from(zbus::zvariant::Str::from(active.to_string()))),
            ("Profiles".to_string(), profiles_value(names)),
        ])
    }

    #[test]
    fn profile_names_round_trip() {
        for p in Profile::ALL {
            assert_eq!(Profile::from_name(p.name()), Some(p));
        }
        assert_eq!(Profile::from_name("quiet"), None);
        assert_eq!(Profile::Balanced.index(), 1);
    }

    #[test]
    fn the_profiles_list_yields_each_profile_key() {
        let value = profiles_value(&["power-saver", "balanced", "performance"]);
        assert_eq!(profile_names(&value), vec!["power-saver", "balanced", "performance"]);
        assert!(profile_names(&Value::from(3u32)).is_empty());
        let no_key: Vec<HashMap<String, Value<'_>>> = vec![HashMap::from([("Driver".to_string(), Value::from("x"))])];
        assert!(profile_names(&Value::from(no_key)).is_empty());
    }

    #[test]
    fn a_missing_profile_is_unavailable() {
        assert_eq!(availability(&["power-saver".into(), "balanced".into()]), [true, true, false]);
        assert_eq!(availability(&[]), [false, false, false]);
        let p = Profiles::from_properties(&ppd("balanced", &["power-saver", "balanced"]));
        assert_eq!(p, Profiles::Present { active: Some(Profile::Balanced), available: [true, true, false] });
        assert!(p.can_set(Profile::PowerSaver));
        assert!(!p.can_set(Profile::Performance));
        assert!(!Profiles::Absent.can_set(Profile::Balanced));
    }

    #[test]
    fn the_active_profile_is_read() {
        let p = Profiles::from_properties(&ppd("performance", &["power-saver", "balanced", "performance"]));
        assert_eq!(p, Profiles::Present { active: Some(Profile::Performance), available: [true; 3] });
        let odd = Profiles::from_properties(&ppd("quiet", &["balanced"]));
        assert_eq!(odd, Profiles::Present { active: None, available: [false, true, false] }, "a custom profile highlights no segment");
    }

    #[test]
    fn upower_states_map_to_charge() {
        assert_eq!(Charge::from_upower(1), Charge::Charging);
        assert_eq!(Charge::from_upower(2), Charge::Discharging);
        assert_eq!(Charge::from_upower(3), Charge::Discharging);
        assert_eq!(Charge::from_upower(4), Charge::Full);
        assert_eq!(Charge::from_upower(5), Charge::Pending);
        assert_eq!(Charge::from_upower(6), Charge::Pending);
        assert_eq!(Charge::from_upower(0), Charge::Unknown);
    }

    #[test]
    fn durations_pad_minutes_after_hours() {
        assert_eq!(duration(4 * 3600 + 10 * 60).as_deref(), Some("4 h 10 min"));
        assert_eq!(duration(3600 + 5 * 60).as_deref(), Some("1 h 05 min"));
        assert_eq!(duration(2 * 3600).as_deref(), Some("2 h 00 min"));
        assert_eq!(duration(45 * 60).as_deref(), Some("45 min"));
        assert_eq!(duration(89).as_deref(), Some("1 min"), "rounded to the nearest minute");
        assert_eq!(duration(10).as_deref(), Some("1 min"), "never 0 min");
        assert_eq!(duration(3599 + 30).as_deref(), Some("1 h 00 min"));
        assert_eq!(duration(0), None);
        assert_eq!(duration(-1), None);
    }

    #[test]
    fn the_headline_follows_the_design() {
        assert_eq!(headline(Charge::Discharging, 15_000), "4 h 10 min left");
        assert_eq!(headline(Charge::Charging, 3_900), "1 h 05 min until full");
        assert_eq!(headline(Charge::Full, 0), "Fully charged");
        assert_eq!(headline(Charge::Full, 3_900), "Fully charged");
        assert_eq!(headline(Charge::Discharging, 0), "Calculating…", "UPower still estimating");
        assert_eq!(headline(Charge::Charging, -1), "Calculating…");
        assert_eq!(headline(Charge::Unknown, 100), "Calculating…");
        assert_eq!(headline(Charge::Pending, 100), "Not charging", "held by a charge threshold");
    }

    #[test]
    fn the_detail_names_the_supply_and_health() {
        assert_eq!(detail(Charge::Discharging, Some(94.2)), "On battery · health 94%");
        assert_eq!(detail(Charge::Charging, Some(93.6)), "Charging · health 94%");
        assert_eq!(detail(Charge::Full, Some(78.671)), "Plugged in · health 79%");
        assert_eq!(detail(Charge::Pending, Some(94.0)), "Plugged in · health 94%");
        assert_eq!(detail(Charge::Pending, None), "Plugged in");
        assert_eq!(detail(Charge::Discharging, None), "On battery");
    }

    fn device(kind: u32, power_supply: bool, capacity: f64, design: f64) -> BatteryDevice {
        BatteryDevice { kind, power_supply, capacity, energy_full_design: design }
    }

    #[test]
    fn health_is_the_system_batterys_capacity() {
        let bat0 = device(2, true, 78.671, 53.0145);
        assert_eq!(health(std::slice::from_ref(&bat0)), Some(78.671));
        let mouse = device(5, false, 50.0, 1.0);
        let line = device(1, true, 0.0, 0.0);
        assert_eq!(health(&[mouse, line, bat0]), Some(78.671), "peripherals and line power are ignored");
        assert_eq!(health(&[device(2, false, 90.0, 10.0)]), None, "a peripheral-reported battery is not the system's");
        assert_eq!(health(&[device(2, true, 0.0, 50.0)]), None, "Capacity 0 is unreported");
        assert_eq!(health(&[]), None);
    }

    #[test]
    fn two_batteries_weigh_by_design_energy() {
        let h = health(&[device(2, true, 100.0, 30.0), device(2, true, 50.0, 10.0)]).unwrap();
        assert!((h - 87.5).abs() < 1e-9);
        let h = health(&[device(2, true, 80.0, 0.0), device(2, true, 90.0, 0.0)]).unwrap();
        assert!((h - 85.0).abs() < 1e-9);
        assert_eq!(health(&[device(2, true, 100.4, 50.0)]), Some(100.0), "clamped");
    }

    #[test]
    fn battery_devices_parse_from_upower_properties() {
        let props = HashMap::from([
            ("Type".to_string(), OwnedValue::from(2u32)),
            ("PowerSupply".to_string(), OwnedValue::from(true)),
            ("Capacity".to_string(), OwnedValue::from(78.671f64)),
            ("EnergyFullDesign".to_string(), OwnedValue::from(53.0145f64)),
        ]);
        assert_eq!(BatteryDevice::from_properties(&props), device(2, true, 78.671, 53.0145));
        assert!(BatteryDevice::from_properties(&props).is_system_battery());
        assert_eq!(BatteryDevice::from_properties(&HashMap::new()), device(0, false, 0.0, 0.0));
    }
}
