//! PipeWire sound and privacy for the control centre: one `pw-dump --monitor` child, its graph, the models and `wpctl` actions.

use std::collections::BTreeMap;
use std::io::{BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use calloop::channel::Sender;
use serde_json::{Map, Value};

type Props = Map<String, Value>;

const V4L2_POLL: Duration = Duration::from_secs(2);
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
const WPCTL_DEADLINE: Duration = Duration::from_secs(5);
/// Processes that hold `/dev/video*` on PipeWire's behalf; their users are already in the graph.
pub const V4L2_SKIP: [&str; 3] = ["pipewire", "wireplumber", "pipewire-media-session"];

#[derive(Debug, Clone, Default, PartialEq)]
struct Node {
    props: Props,
    state: String,
    volume: Option<(f32, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Link {
    output: u32,
    input: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Meta {
    name: Option<String>,
    entries: BTreeMap<String, String>,
}

/// The PipeWire objects the models need, merged from `pw-dump` output.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    nodes: BTreeMap<u32, Node>,
    devices: BTreeMap<u32, Props>,
    clients: BTreeMap<u32, Props>,
    links: BTreeMap<u32, Link>,
    meta: BTreeMap<u32, Meta>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputIcon {
    Speakers,
    Headphones,
    Monitor,
}

impl OutputIcon {
    pub fn design_icon(self) -> &'static str {
        match self {
            Self::Speakers => "out-speakers",
            Self::Headphones => "out-headphones",
            Self::Monitor => "out-monitor",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sink {
    pub id: u32,
    pub node_name: String,
    pub name: String,
    pub icon: OutputIcon,
    pub volume: f32,
    pub muted: bool,
    /// `api.bluez5.address`, uppercase, for a Bluetooth sink.
    pub bluez_address: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub id: u32,
    pub node_name: String,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
}

/// Every `Stream/Output/Audio` node of one application.
#[derive(Debug, Clone, PartialEq)]
pub struct AppStream {
    pub name: String,
    pub ids: Vec<u32>,
    pub pid: Option<u32>,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyKind {
    Microphone,
    Camera,
}

impl PrivacyKind {
    pub fn what(self) -> &'static str {
        match self {
            Self::Microphone => "Microphone",
            Self::Camera => "Camera",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Microphone => "privacy-mic",
            Self::Camera => "privacy-camera",
        }
    }
}

/// One privacy row: an application using the microphone or the camera.
#[derive(Debug, Clone, PartialEq)]
pub struct PrivacyUser {
    pub kind: PrivacyKind,
    pub app: String,
    pub pid: Option<u32>,
    /// The capture streams to mute on Stop; empty for a direct v4l2 user.
    pub node_ids: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundState {
    pub sinks: Vec<Sink>,
    pub default_sink: Option<usize>,
    pub sources: Vec<Source>,
    pub default_source: Option<usize>,
    pub apps: Vec<AppStream>,
    pub privacy: Vec<PrivacyUser>,
    /// Bluetooth addresses whose sink has a running playback stream.
    pub bluez_playing: Vec<String>,
}

impl SoundState {
    pub fn master(&self) -> Option<&Sink> {
        self.sinks.get(self.default_sink?)
    }

    pub fn input(&self) -> Option<&Source> {
        self.sources.get(self.default_source?)
    }

    pub fn in_use(&self) -> bool {
        !self.privacy.is_empty()
    }
}

/// A process holding `/dev/video*` open without PipeWire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V4l2User {
    pub pid: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    State(SoundState),
    /// No `pw-dump`, or no PipeWire to talk to.
    Absent,
    DirectCamera(Vec<V4l2User>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Node(u32),
    DefaultSink,
    DefaultSource,
}

impl Target {
    fn arg(self) -> String {
        match self {
            Self::Node(id) => id.to_string(),
            Self::DefaultSink => "@DEFAULT_AUDIO_SINK@".into(),
            Self::DefaultSource => "@DEFAULT_AUDIO_SOURCE@".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mute {
    On,
    Off,
    Toggle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    SetDefault(u32),
    /// `volume` on wpctl's cubic scale, as the models report it.
    SetVolume { target: Target, volume: f32 },
    /// Plus or minus 5%, capped at 100%.
    StepVolume { target: Target, up: bool },
    SetMute { target: Target, mute: Mute },
}

fn str_prop<'a>(props: &'a Props, key: &str) -> Option<&'a str> {
    props.get(key)?.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn u32_prop(props: &Props, key: &str) -> Option<u32> {
    match props.get(key)? {
        Value::Number(n) => n.as_u64().and_then(|v| u32::try_from(v).ok()),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The nick, else the description, else the node name (as `audio.rs`'s `parse_description`).
pub fn short_name(props: &Props) -> String {
    ["node.nick", "node.description", "node.name"].iter().find_map(|k| str_prop(props, k)).map(tidy).unwrap_or_default()
}

/// wpctl's cubic scale: the cube root of the mean channel amplitude.
pub fn ui_volume(channel_volumes: &[f64]) -> f32 {
    if channel_volumes.is_empty() {
        return 0.0;
    }
    let mean = channel_volumes.iter().sum::<f64>() / channel_volumes.len() as f64;
    mean.max(0.0).cbrt() as f32
}

fn parse_volume(params: &Value) -> Option<(f32, bool)> {
    params.get("Props")?.as_array()?.iter().find_map(|p| {
        let volumes: Vec<f64> = p.get("channelVolumes")?.as_array()?.iter().filter_map(Value::as_f64).collect();
        let muted = p.get("mute").and_then(Value::as_bool).unwrap_or(false);
        Some((ui_volume(&volumes), muted))
    })
}

pub fn output_icon(node: &Props, device: Option<&Props>) -> OutputIcon {
    let empty = Props::new();
    let device = device.unwrap_or(&empty);
    let form = str_prop(node, "device.form-factor").or_else(|| str_prop(device, "device.form-factor"));
    match form {
        Some("headphone" | "headset" | "hands-free" | "handset") => return OutputIcon::Headphones,
        Some("tv") => return OutputIcon::Monitor,
        Some("internal" | "speaker" | "computer" | "hifi" | "portable" | "car") => return OutputIcon::Speakers,
        _ => {}
    }
    // ACP puts the port's icon on the node as `device.icon_name`; the card-wide `device.icon-name` is generic.
    let icons = [str_prop(node, "device.icon_name"), str_prop(node, "device.icon-name"), str_prop(device, "device.icon-name")];
    for icon in icons.into_iter().flatten() {
        if icon.contains("headphone") || icon.contains("headset") {
            return OutputIcon::Headphones;
        }
        if icon.contains("video-display") || icon.contains("hdmi") {
            return OutputIcon::Monitor;
        }
    }
    let hint = [str_prop(node, "device.profile.name"), str_prop(node, "node.name")].into_iter().flatten().collect::<Vec<_>>().join(" ").to_lowercase();
    if hint.contains("hdmi") || hint.contains("displayport") {
        return OutputIcon::Monitor;
    }
    OutputIcon::Speakers
}

fn meta_value(value: &Value) -> Option<String> {
    match value {
        Value::Object(o) => o.get("name")?.as_str().map(str::to_string),
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Object(o)) => o.get("name")?.as_str().map(str::to_string),
            _ => Some(s.clone()),
        },
        _ => None,
    }
}

impl Graph {
    /// Applies one `pw-dump` value: an array of objects, or one object.
    pub fn apply(&mut self, value: &Value) {
        match value {
            Value::Array(items) => items.iter().for_each(|o| self.apply_object(o)),
            Value::Object(_) => self.apply_object(value),
            _ => {}
        }
    }

    /// Reads concatenated JSON values to EOF, calling `on_change` after each.
    pub fn feed<R: Read>(&mut self, reader: R, mut on_change: impl FnMut(&Graph) -> bool) -> Result<(), serde_json::Error> {
        for value in serde_json::Deserializer::from_reader(reader).into_iter::<Value>() {
            self.apply(&value?);
            if !on_change(self) {
                break;
            }
        }
        Ok(())
    }

    fn remove(&mut self, id: u32) {
        self.nodes.remove(&id);
        self.devices.remove(&id);
        self.clients.remove(&id);
        self.links.remove(&id);
        self.meta.remove(&id);
    }

    fn known_kind(&self, id: u32) -> Option<&'static str> {
        if self.nodes.contains_key(&id) {
            Some("Node")
        } else if self.devices.contains_key(&id) {
            Some("Device")
        } else if self.clients.contains_key(&id) {
            Some("Client")
        } else if self.links.contains_key(&id) {
            Some("Link")
        } else if self.meta.contains_key(&id) {
            Some("Metadata")
        } else {
            None
        }
    }

    fn apply_object(&mut self, o: &Value) {
        let Some(id) = o.get("id").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) else {
            return;
        };
        if o.get("info").is_some_and(Value::is_null) || o.get("metadata").is_some_and(Value::is_null) {
            self.remove(id);
            return;
        }
        let kind = o.get("type").and_then(Value::as_str).map(|t| t.rsplit(':').next().unwrap_or(t)).or_else(|| self.known_kind(id));
        let info = o.get("info").and_then(Value::as_object);
        let info_props = info.and_then(|i| i.get("props")).and_then(Value::as_object);
        match kind {
            Some("Node") => {
                let node = self.nodes.entry(id).or_default();
                if let Some(props) = info_props {
                    node.props = props.clone();
                }
                if let Some(state) = info.and_then(|i| i.get("state")).and_then(Value::as_str) {
                    node.state = state.to_string();
                }
                if let Some(volume) = info.and_then(|i| i.get("params")).and_then(parse_volume) {
                    node.volume = Some(volume);
                }
            }
            Some("Device") => {
                if let Some(props) = info_props {
                    self.devices.insert(id, props.clone());
                }
            }
            Some("Client") => {
                if let Some(props) = info_props {
                    self.clients.insert(id, props.clone());
                }
            }
            Some("Link") => {
                let end = |key| info?.get(key)?.as_u64().and_then(|v| u32::try_from(v).ok());
                if let (Some(output), Some(input)) = (end("output-node-id"), end("input-node-id")) {
                    self.links.insert(id, Link { output, input });
                }
            }
            Some("Metadata") => {
                let meta = self.meta.entry(id).or_default();
                if let Some(name) = o.get("props").and_then(|p| p.get("metadata.name")).and_then(Value::as_str) {
                    meta.name = Some(name.to_string());
                }
                for entry in o.get("metadata").and_then(Value::as_array).into_iter().flatten() {
                    if entry.get("subject").and_then(Value::as_u64).unwrap_or(0) != 0 {
                        continue;
                    }
                    let Some(key) = entry.get("key").and_then(Value::as_str) else {
                        meta.entries.clear();
                        continue;
                    };
                    match entry.get("value").and_then(meta_value) {
                        Some(v) => meta.entries.insert(key.to_string(), v),
                        None => meta.entries.remove(key),
                    };
                }
            }
            _ => {}
        }
    }

    fn default_name(&self, key: &str) -> Option<&str> {
        let meta = self.meta.values().find(|m| m.name.as_deref() == Some("default"))?;
        meta.entries.get(key).map(String::as_str)
    }

    fn class(&self, id: u32) -> Option<&str> {
        str_prop(&self.nodes.get(&id)?.props, "media.class")
    }

    fn running(&self, id: u32) -> bool {
        self.nodes.get(&id).is_some_and(|n| n.state == "running")
    }

    fn upstream(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.links.values().filter(move |l| l.input == id).map(|l| l.output)
    }

    fn downstream(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.links.values().filter(move |l| l.output == id).map(|l| l.input)
    }

    fn client_of(&self, node: &Node) -> Option<&Props> {
        self.clients.get(&u32_prop(&node.props, "client.id")?)
    }

    fn app_of(&self, node: &Node) -> (String, Option<u32>) {
        let client = self.client_of(node);
        let name = str_prop(&node.props, "application.name")
            .or_else(|| client.and_then(|c| str_prop(c, "application.name")))
            .map(tidy)
            .unwrap_or_else(|| short_name(&node.props));
        let pid = u32_prop(&node.props, "application.process.id").or_else(|| client.and_then(|c| u32_prop(c, "application.process.id")));
        (name, pid)
    }

    fn pick_default(&self, ids: &[u32], keys: [&str; 2]) -> Option<usize> {
        let by_name = |name: &str| ids.iter().position(|id| str_prop(&self.nodes[id].props, "node.name") == Some(name));
        keys.iter().find_map(|k| self.default_name(k).and_then(by_name)).or_else(|| {
            let priority = |i: &usize| u32_prop(&self.nodes[&ids[*i]].props, "priority.session").unwrap_or(0);
            (0..ids.len()).max_by_key(priority)
        })
    }

    fn bluez_address(&self, node: &Node) -> Option<String> {
        let device = self.devices.get(&u32_prop(&node.props, "device.id")?);
        let bluez = str_prop(&node.props, "device.api") == Some("bluez5") || device.is_some_and(|d| str_prop(d, "device.api") == Some("bluez5"));
        let address = str_prop(&node.props, "api.bluez5.address").or_else(|| device.and_then(|d| str_prop(d, "api.bluez5.address")));
        address.filter(|_| bluez || str_prop(&node.props, "api.bluez5.address").is_some()).map(str::to_uppercase)
    }

    pub fn model(&self) -> SoundState {
        let ids_of = |classes: &[&str]| -> Vec<u32> {
            self.nodes.iter().filter(|(_, n)| str_prop(&n.props, "media.class").is_some_and(|c| classes.contains(&c))).map(|(id, _)| *id).collect()
        };
        let mut sink_ids = ids_of(&["Audio/Sink"]);
        sink_ids.sort_by_key(|id| (std::cmp::Reverse(u32_prop(&self.nodes[id].props, "priority.session").unwrap_or(0)), *id));
        let source_ids = ids_of(&["Audio/Source", "Audio/Source/Virtual"]);

        let sinks: Vec<Sink> = sink_ids
            .iter()
            .map(|id| {
                let n = &self.nodes[id];
                let device = u32_prop(&n.props, "device.id").and_then(|d| self.devices.get(&d));
                let (volume, muted) = n.volume.unwrap_or((1.0, false));
                Sink {
                    id: *id,
                    node_name: str_prop(&n.props, "node.name").unwrap_or_default().to_string(),
                    name: short_name(&n.props),
                    icon: output_icon(&n.props, device),
                    volume,
                    muted,
                    bluez_address: self.bluez_address(n),
                }
            })
            .collect();
        let sources: Vec<Source> = source_ids
            .iter()
            .map(|id| {
                let n = &self.nodes[id];
                let (volume, muted) = n.volume.unwrap_or((1.0, false));
                Source { id: *id, node_name: str_prop(&n.props, "node.name").unwrap_or_default().to_string(), name: short_name(&n.props), volume, muted }
            })
            .collect();

        let mut apps: Vec<AppStream> = Vec::new();
        for id in ids_of(&["Stream/Output/Audio"]) {
            let n = &self.nodes[&id];
            let (name, pid) = self.app_of(n);
            let (volume, muted) = n.volume.unwrap_or((1.0, false));
            match apps.iter_mut().find(|a| a.name == name) {
                Some(app) => {
                    app.ids.push(id);
                    app.muted &= muted;
                }
                None => apps.push(AppStream { name, ids: vec![id], pid, volume, muted }),
            }
        }

        let mut privacy: Vec<PrivacyUser> = Vec::new();
        let mut add = |kind, (app, pid): (String, Option<u32>), id| match privacy.iter_mut().find(|u| u.kind == kind && u.app == app) {
            Some(user) => {
                if !user.node_ids.contains(&id) {
                    user.node_ids.push(id);
                }
            }
            None => privacy.push(PrivacyUser { kind, app, pid, node_ids: vec![id] }),
        };
        for id in ids_of(&["Stream/Input/Audio"]) {
            let n = &self.nodes[&id];
            let monitor = n.props.get("stream.monitor").and_then(Value::as_bool) == Some(true)
                || n.props.get("stream.capture.sink").and_then(Value::as_bool) == Some(true);
            let ups: Vec<u32> = self.upstream(id).collect();
            // A capture linked only to sinks records their monitor ports (a level meter), not the microphone.
            let from_sinks = !ups.is_empty() && ups.iter().all(|u| self.class(*u) == Some("Audio/Sink"));
            let muted = n.volume.is_some_and(|(_, m)| m);
            if self.running(id) && !monitor && !from_sinks && !muted {
                add(PrivacyKind::Microphone, self.app_of(n), id);
            }
        }
        for camera in ids_of(&["Video/Source"]) {
            let consumers: Vec<u32> = self.downstream(camera).filter(|c| self.running(*c)).collect();
            for consumer in consumers {
                add(PrivacyKind::Camera, self.app_of(&self.nodes[&consumer]), consumer);
            }
        }

        let mut bluez_playing: Vec<String> = sinks
            .iter()
            .filter(|s| s.bluez_address.is_some())
            .filter(|s| self.upstream(s.id).any(|u| self.class(u) == Some("Stream/Output/Audio") && self.running(u)))
            .filter_map(|s| s.bluez_address.clone())
            .collect();
        bluez_playing.sort();
        bluez_playing.dedup();

        SoundState {
            default_sink: self.pick_default(&sink_ids, ["default.audio.sink", "default.configured.audio.sink"]),
            default_source: self.pick_default(&source_ids, ["default.audio.source", "default.configured.audio.source"]),
            sinks,
            sources,
            apps,
            privacy,
            bluez_playing,
        }
    }
}

/// Adds a Camera row for each direct v4l2 user whose pid has none yet.
pub fn merge_direct_camera(privacy: &[PrivacyUser], direct: &[V4l2User]) -> Vec<PrivacyUser> {
    let mut out = privacy.to_vec();
    for user in direct {
        if out.iter().any(|u| u.kind == PrivacyKind::Camera && u.pid == Some(user.pid)) {
            continue;
        }
        let mut chars = user.name.chars();
        let app = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
        out.push(PrivacyUser { kind: PrivacyKind::Camera, app, pid: Some(user.pid), node_ids: Vec::new() });
    }
    out
}

/// Processes under `proc_root` with an fd on `/dev/video*`, minus those named in `skip`.
pub fn scan_v4l2_users(proc_root: &Path, skip: &[&str]) -> Vec<V4l2User> {
    let Ok(entries) = std::fs::read_dir(proc_root) else {
        return Vec::new();
    };
    let mut users: Vec<V4l2User> = entries
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let dir = entry.path();
            let holds = std::fs::read_dir(dir.join("fd"))
                .ok()?
                .flatten()
                .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| t.to_string_lossy().starts_with("/dev/video")));
            if !holds {
                return None;
            }
            let name = std::fs::read_to_string(dir.join("comm")).map(|s| s.trim().to_string()).unwrap_or_default();
            (!skip.contains(&name.as_str())).then_some(V4l2User { pid, name })
        })
        .collect();
    users.sort_by_key(|u| u.pid);
    users
}

pub fn wpctl_args(request: &Request) -> Vec<String> {
    match request {
        Request::SetDefault(id) => vec!["set-default".into(), id.to_string()],
        Request::SetVolume { target, volume } => vec!["set-volume".into(), target.arg(), format!("{:.3}", volume.clamp(0.0, 1.0))],
        Request::StepVolume { target, up } => {
            vec!["set-volume".into(), "-l".into(), "1.0".into(), target.arg(), if *up { "5%+" } else { "5%-" }.into()]
        }
        Request::SetMute { target, mute } => {
            let arg = match mute {
                Mute::On => "1",
                Mute::Off => "0",
                Mute::Toggle => "toggle",
            };
            vec!["set-mute".into(), target.arg(), arg.into()]
        }
    }
}

/// Drops every `SetVolume` that a later one for the same target supersedes.
pub fn coalesce(requests: Vec<Request>) -> Vec<Request> {
    let mut out: Vec<Request> = Vec::new();
    for (i, request) in requests.iter().enumerate() {
        if let Request::SetVolume { target, .. } = request {
            let later = requests[i + 1..].iter().any(|r| matches!(r, Request::SetVolume { target: t, .. } if t == target));
            if later {
                continue;
            }
        }
        out.push(request.clone());
    }
    out
}

pub fn on_path(binary: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(binary).is_file()))
}

/// Starts the monitor, request and v4l2 threads; `None` (after an `Absent`) when `pw-dump` is missing.
pub fn spawn(events: Sender<Event>) -> Option<mpsc::Sender<Request>> {
    if !on_path("pw-dump") {
        tracing::info!("pw-dump not found; sound and privacy are unavailable");
        let _ = events.send(Event::Absent);
        return None;
    }
    let (scan_tx, scan_rx) = mpsc::channel::<bool>();
    let (tx, rx) = mpsc::channel::<Request>();
    let v4l2_events = events.clone();
    let started = [
        std::thread::Builder::new().name("spatil-v4l2".into()).spawn(move || watch_v4l2(scan_rx, v4l2_events)).is_ok(),
        std::thread::Builder::new().name("spatil-pipewire-rpc".into()).spawn(move || serve(rx)).is_ok(),
        std::thread::Builder::new().name("spatil-pipewire".into()).spawn(move || monitor(events, scan_tx)).is_ok(),
    ];
    if started.contains(&false) {
        tracing::warn!("could not start the PipeWire threads");
        return None;
    }
    Some(tx)
}

fn monitor(events: Sender<Event>, scan: mpsc::Sender<bool>) {
    let mut backoff = BACKOFF_MIN;
    let mut absent_sent = false;
    loop {
        let started = Instant::now();
        let Some(alive) = run_once(&events, &scan, &mut absent_sent) else {
            return;
        };
        let _ = scan.send(false);
        if !absent_sent {
            if events.send(Event::Absent).is_err() {
                return;
            }
            absent_sent = true;
        }
        if alive && started.elapsed() > BACKOFF_MAX {
            backoff = BACKOFF_MIN;
        }
        tracing::info!("pw-dump exited; restarting in {}s", backoff.as_secs());
        std::thread::sleep(backoff);
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

/// One `pw-dump --monitor` lifetime: `Some(produced anything)`, or `None` once the compositor is gone.
fn run_once(events: &Sender<Event>, scan: &mpsc::Sender<bool>, absent_sent: &mut bool) -> Option<bool> {
    let spawned = Command::new("pw-dump").args(["--monitor", "--no-colors"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!("could not start pw-dump: {err}");
            return Some(false);
        }
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.try_wait();
        return Some(false);
    };
    let mut graph = Graph::default();
    let mut last: Option<SoundState> = None;
    let mut in_use = false;
    let mut gone = false;
    let result = graph.feed(BufReader::new(stdout), |g| {
        let state = g.model();
        if last.as_ref() == Some(&state) {
            return true;
        }
        if state.in_use() != in_use {
            in_use = state.in_use();
            let _ = scan.send(in_use);
        }
        last = Some(state.clone());
        *absent_sent = false;
        gone = events.send(Event::State(state)).is_err();
        !gone
    });
    if let Err(err) = result {
        tracing::warn!("pw-dump output did not parse: {err}");
    }
    let _ = child.kill();
    // Spatil ignores SIGCHLD, so the kernel reaps the child; this only tidies up when it does not.
    let _ = child.try_wait();
    if gone { None } else { Some(last.is_some()) }
}

fn serve(rx: Receiver<Request>) {
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        batch.extend(rx.try_iter());
        for request in coalesce(batch) {
            run_wpctl(&wpctl_args(&request));
        }
    }
}

fn run_wpctl(args: &[String]) {
    // Reading stdout to EOF waits for the command without `wait`, which SIGCHLD being ignored breaks.
    let spawned = Command::new("wpctl").args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    match spawned {
        Ok(mut child) => {
            // A wpctl stuck on a hung PipeWire must not hold up every later request.
            if let Some(mut out) = child.stdout.take() {
                let (done, finished) = mpsc::channel();
                let reader = std::thread::Builder::new().name("spatil-wpctl".into()).spawn(move || {
                    let _ = out.read_to_end(&mut Vec::new());
                    let _ = done.send(());
                });
                if reader.is_err() || finished.recv_timeout(WPCTL_DEADLINE).is_err() {
                    tracing::warn!("wpctl {} did not finish; killed", args.join(" "));
                    let _ = child.kill();
                }
            }
            let _ = child.try_wait();
        }
        Err(err) => tracing::warn!("wpctl {} failed: {err}", args.join(" ")),
    }
}

fn watch_v4l2(rx: Receiver<bool>, events: Sender<Event>) {
    let mut active = false;
    let mut last: Vec<V4l2User> = Vec::new();
    loop {
        let message = if active { rx.recv_timeout(V4L2_POLL) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        let users = match message {
            Ok(on) => {
                active = on;
                if on { scan_v4l2_users(Path::new("/proc"), &V4L2_SKIP) } else { Vec::new() }
            }
            Err(RecvTimeoutError::Timeout) => scan_v4l2_users(Path::new("/proc"), &V4L2_SKIP),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if users != last {
            last = users.clone();
            if events.send(Event::DirectCamera(users)).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const IDLE: &str = include_str!("testdata/pw-dump-idle.json");

    fn idle() -> Graph {
        let mut g = Graph::default();
        g.feed(IDLE.as_bytes(), |_| true).expect("fixture parses");
        g
    }

    fn node(id: u32, class: &str, state: &str, props: Value) -> Value {
        let mut p = props.as_object().cloned().unwrap_or_default();
        p.insert("media.class".into(), json!(class));
        json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"state": state, "props": p, "params": {}}})
    }

    fn link(id: u32, output: u32, input: u32) -> Value {
        json!({"id": id, "type": "PipeWire:Interface:Link", "info": {"output-node-id": output, "input-node-id": input, "state": "active"}})
    }

    fn with(values: Vec<Value>) -> Graph {
        let mut g = idle();
        g.apply(&Value::Array(values));
        g
    }

    #[test]
    fn the_captured_dump_yields_the_sinks_named_by_nick_with_mapped_icons() {
        let s = idle().model();
        let sinks: Vec<_> = s.sinks.iter().map(|s| (s.id, s.name.as_str(), s.icon)).collect();
        assert_eq!(
            sinks,
            vec![
                (94, "ThinkPad USB-C Dock Audio", OutputIcon::Speakers),
                (58, "Headphones", OutputIcon::Headphones),
                (88, "LG ULTRAWIDE", OutputIcon::Monitor),
                (74, "HDMI 2", OutputIcon::Monitor),
                (59, "HDMI 3", OutputIcon::Monitor),
            ]
        );
        let master = s.master().expect("default sink");
        assert_eq!(master.id, 88);
        assert!((master.volume - 0.38).abs() < 0.005, "wpctl shows 0.38, got {}", master.volume);
        assert!(!master.muted);
        assert!(s.apps.is_empty() && s.privacy.is_empty() && s.bluez_playing.is_empty());
    }

    #[test]
    fn outputs_sort_by_priority_then_id() {
        let g = with(vec![
            node(600, "Audio/Sink", "idle", json!({"node.nick": "Tie B", "priority.session": 1009})),
            node(590, "Audio/Sink", "idle", json!({"node.nick": "Tie A", "priority.session": 1009})),
            node(610, "Audio/Sink", "idle", json!({"node.nick": "Unranked"})),
        ]);
        let ids: Vec<u32> = g.model().sinks.iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![94, 58, 590, 600, 88, 74, 59, 610]);
        assert_eq!(g.model().master().map(|m| m.id), Some(88), "the default is found by name, not position");
    }

    #[test]
    fn the_captured_dump_yields_the_sources_and_the_default_input() {
        let s = idle().model();
        assert_eq!(s.sources.iter().map(|s| s.id).collect::<Vec<_>>(), vec![44, 80, 93]);
        assert_eq!(s.input().map(|i| i.name.as_str()), Some("Digital Microphone"));
    }

    #[test]
    fn volume_is_the_cube_root_of_the_mean_channel_amplitude() {
        assert!((ui_volume(&[0.125, 0.125]) - 0.5).abs() < 1e-6);
        assert!((ui_volume(&[0.0, 0.25]) - 0.5).abs() < 1e-6);
        assert_eq!(ui_volume(&[]), 0.0);
        let params = json!({"Props": [{"device": "hw:0"}, {"channelVolumes": [1.0, 1.0], "mute": true}]});
        assert_eq!(parse_volume(&params), Some((1.0, true)));
    }

    #[test]
    fn concatenated_arrays_stream_and_a_removed_default_falls_back_to_the_configured_one() {
        let text = format!("{IDLE}\n[\n  {{ \"id\": 88, \"info\": null }}\n]\n");
        let mut g = Graph::default();
        let mut seen = 0;
        g.feed(text.as_bytes(), |_| {
            seen += 1;
            true
        })
        .unwrap();
        assert_eq!(seen, 2);
        let s = g.model();
        assert!(s.sinks.iter().all(|s| s.id != 88));
        assert_eq!(s.master().map(|m| m.id), Some(58), "default.configured.audio.sink");
    }

    #[test]
    fn metadata_deltas_change_and_remove_defaults() {
        let mut g = idle();
        g.apply(&json!([{"id": 40, "type": "PipeWire:Interface:Metadata", "metadata": [
            {"subject": 0, "key": "default.audio.sink", "type": "Spa:String:JSON", "value": "{\"name\":\"alsa_output.usb-Lenovo_ThinkPad_USB-C_Dock_Audio_000000000000-00.analog-stereo\"}"}
        ]}]));
        assert_eq!(g.model().master().map(|m| m.id), Some(94), "a JSON string value");
        g.apply(&json!([{"id": 40, "type": "PipeWire:Interface:Metadata", "metadata": [
            {"subject": 0, "key": "default.audio.sink", "type": null, "value": null},
            {"subject": 0, "key": "default.configured.audio.sink", "type": null, "value": null}
        ]}]));
        assert_eq!(g.model().master().map(|m| m.id), Some(94), "no defaults: the highest priority.session");
        g.apply(&json!([{"id": 40, "metadata": null}]));
        assert!(g.model().input().is_some());
    }

    #[test]
    fn a_partial_update_keeps_what_it_does_not_mention() {
        let mut g = idle();
        g.apply(&json!([{"id": 88, "info": {"state": "running", "params": {"Props": []}}}]));
        let s = g.model();
        let m = s.master().unwrap();
        assert_eq!(m.name, "LG ULTRAWIDE");
        assert!((m.volume - 0.38).abs() < 0.005);
        assert!(g.running(88));
    }

    #[test]
    fn playback_streams_group_per_application() {
        let g = with(vec![
            json!({"id": 300, "type": "PipeWire:Interface:Client", "info": {"props": {"application.name": "Music", "application.process.id": 777}}}),
            node(200, "Stream/Output/Audio", "running", json!({"application.name": "Firefox", "application.process.id": 4100, "node.name": "Firefox"})),
            node(201, "Stream/Output/Audio", "idle", json!({"application.name": "Firefox", "application.process.id": "4100"})),
            node(202, "Stream/Output/Audio", "running", json!({"client.id": 300, "node.name": "spotify"})),
            json!({"id": 200, "info": {"params": {"Props": [{"channelVolumes": [0.512, 0.512], "mute": false}]}}}),
        ]);
        let apps = g.model().apps;
        assert_eq!(apps.len(), 2);
        assert_eq!((apps[0].name.as_str(), apps[0].ids.clone(), apps[0].pid), ("Firefox", vec![200, 201], Some(4100)));
        assert!((apps[0].volume - 0.8).abs() < 1e-4);
        assert_eq!((apps[1].name.as_str(), apps[1].pid), ("Music", Some(777)));
    }

    #[test]
    fn the_microphone_rows_are_running_captures_one_per_application() {
        let g = with(vec![
            node(210, "Stream/Input/Audio", "running", json!({"application.name": "Discord", "application.process.id": 4242})),
            node(211, "Stream/Input/Audio", "running", json!({"application.name": "Discord", "application.process.id": 4242})),
            link(500, 80, 210),
            node(212, "Stream/Input/Audio", "running", json!({"application.name": "Volume meter"})),
            link(501, 88, 212),
            node(213, "Stream/Input/Audio", "running", json!({"application.name": "OBS", "stream.monitor": true})),
            node(214, "Stream/Input/Audio", "idle", json!({"application.name": "Zoom"})),
        ]);
        let p = g.model().privacy;
        assert_eq!(p, vec![PrivacyUser { kind: PrivacyKind::Microphone, app: "Discord".into(), pid: Some(4242), node_ids: vec![210, 211] }]);
        let mut g = g;
        g.apply(&json!([{"id": 210, "info": {"params": {"Props": [{"channelVolumes": [1.0], "mute": true}]}}}]));
        assert_eq!(g.model().privacy[0].node_ids, vec![211], "Stop mutes a stream, which takes it off the row");
    }

    #[test]
    fn the_camera_row_is_a_running_consumer_of_a_video_source() {
        let mut g = with(vec![
            json!({"id": 301, "type": "PipeWire:Interface:Client", "info": {"props": {"application.name": "Firefox", "application.process.id": 4100}}}),
            node(220, "Stream/Input/Video", "running", json!({"client.id": 301})),
            link(502, 85, 220),
        ]);
        let p = g.model().privacy;
        assert_eq!(p, vec![PrivacyUser { kind: PrivacyKind::Camera, app: "Firefox".into(), pid: Some(4100), node_ids: vec![220] }]);
        g.apply(&json!([{"id": 220, "info": {"state": "paused"}}]));
        assert!(g.model().privacy.is_empty());
        g.apply(&json!([{"id": 220, "info": {"state": "running"}}, {"id": 502, "info": null}]));
        assert!(g.model().privacy.is_empty(), "no link, no camera");
    }

    #[test]
    fn a_bluez_sink_with_a_running_stream_is_playing_sound() {
        let mut g = with(vec![
            json!({"id": 400, "type": "PipeWire:Interface:Device", "info": {"props": {"device.api": "bluez5", "api.bluez5.address": "aa:bb:cc:dd:ee:ff", "device.form-factor": "headphone"}}}),
            node(401, "Audio/Sink", "running", json!({"device.id": 400, "device.api": "bluez5", "node.name": "bluez_output.AA_BB", "node.description": "WH-1000XM4"})),
            node(402, "Stream/Output/Audio", "running", json!({"application.name": "Firefox"})),
            link(503, 402, 401),
        ]);
        let s = g.model();
        let bt = s.sinks.iter().find(|s| s.id == 401).unwrap();
        assert_eq!((bt.name.as_str(), bt.icon), ("WH-1000XM4", OutputIcon::Headphones));
        assert_eq!(s.bluez_playing, vec!["AA:BB:CC:DD:EE:FF".to_string()]);
        g.apply(&json!([{"id": 402, "info": {"state": "idle"}}]));
        assert!(g.model().bluez_playing.is_empty());
    }

    #[test]
    fn icons_map_from_form_factor_then_icon_names_then_hdmi_hints() {
        let p = |v: Value| v.as_object().cloned().unwrap();
        assert_eq!(output_icon(&p(json!({"device.form-factor": "headset"})), None), OutputIcon::Headphones);
        assert_eq!(output_icon(&p(json!({"device.form-factor": "tv"})), None), OutputIcon::Monitor);
        assert_eq!(output_icon(&p(json!({})), Some(&p(json!({"device.icon-name": "audio-headphones-bluetooth"})))), OutputIcon::Headphones);
        assert_eq!(output_icon(&p(json!({"device.icon_name": "video-display"})), None), OutputIcon::Monitor);
        assert_eq!(output_icon(&p(json!({"node.name": "alsa_output.pci-0000_01_00.1.hdmi-stereo"})), None), OutputIcon::Monitor);
        assert_eq!(output_icon(&p(json!({"device.icon-name": "audio-card-analog-usb"})), None), OutputIcon::Speakers);
        assert_eq!(OutputIcon::Monitor.design_icon(), "out-monitor");
    }

    #[test]
    fn the_short_name_prefers_the_nick_and_tidies_whitespace() {
        let p = |v: Value| v.as_object().cloned().unwrap();
        assert_eq!(short_name(&p(json!({"node.nick": " Speaker ", "node.description": "500 Series"}))), "Speaker");
        assert_eq!(short_name(&p(json!({"node.nick": "", "node.description": "USB\n  DAC"}))), "USB DAC");
    }

    #[test]
    fn broken_output_stops_the_stream_after_applying_what_came_before() {
        let mut g = Graph::default();
        let text = r#"[{"id": 5, "type": "PipeWire:Interface:Node", "info": {"state": "idle", "props": {"media.class": "Audio/Sink", "node.nick": "A"}}}] [{"id": "#;
        assert!(g.feed(text.as_bytes(), |_| true).is_err());
        assert_eq!(g.model().sinks.len(), 1);
    }

    #[test]
    fn an_empty_graph_has_no_devices() {
        let s = Graph::default().model();
        assert!(s.sinks.is_empty() && s.master().is_none() && s.input().is_none() && !s.in_use());
        assert!(!on_path("spatil-no-such-binary"));
    }

    #[test]
    fn wpctl_arguments_for_every_request() {
        let a = |r| wpctl_args(&r).join(" ");
        assert_eq!(a(Request::SetDefault(58)), "set-default 58");
        assert_eq!(a(Request::SetVolume { target: Target::Node(200), volume: 0.8 }), "set-volume 200 0.800");
        assert_eq!(a(Request::SetVolume { target: Target::DefaultSink, volume: 1.7 }), "set-volume @DEFAULT_AUDIO_SINK@ 1.000");
        assert_eq!(a(Request::StepVolume { target: Target::DefaultSink, up: true }), "set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+");
        assert_eq!(a(Request::StepVolume { target: Target::DefaultSink, up: false }), "set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%-");
        assert_eq!(a(Request::SetMute { target: Target::DefaultSink, mute: Mute::Toggle }), "set-mute @DEFAULT_AUDIO_SINK@ toggle");
        assert_eq!(a(Request::SetMute { target: Target::DefaultSource, mute: Mute::Toggle }), "set-mute @DEFAULT_AUDIO_SOURCE@ toggle");
        assert_eq!(a(Request::SetMute { target: Target::Node(210), mute: Mute::On }), "set-mute 210 1");
        assert_eq!(a(Request::SetMute { target: Target::Node(210), mute: Mute::Off }), "set-mute 210 0");
    }

    #[test]
    fn a_drag_coalesces_to_the_last_volume_per_target() {
        let v = |id, volume| Request::SetVolume { target: Target::Node(id), volume };
        let mute = Request::SetMute { target: Target::Node(1), mute: Mute::On };
        let out = coalesce(vec![v(1, 0.1), v(1, 0.2), mute.clone(), v(2, 0.3), v(1, 0.4)]);
        assert_eq!(out, vec![mute, v(2, 0.3), v(1, 0.4)]);
    }

    #[test]
    fn direct_v4l2_users_are_found_in_a_fake_proc_tree() {
        let root = std::env::temp_dir().join(format!("spatil-fake-proc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let proc_entry = |pid: &str, comm: &str, fds: &[&str]| {
            let dir = root.join(pid);
            std::fs::create_dir_all(dir.join("fd")).unwrap();
            std::fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
            for (i, target) in fds.iter().enumerate() {
                std::os::unix::fs::symlink(target, dir.join("fd").join(i.to_string())).unwrap();
            }
        };
        proc_entry("123", "cheese", &["/dev/null", "/dev/video0"]);
        proc_entry("200", "pipewire", &["/dev/video0"]);
        proc_entry("321", "bash", &["/dev/pts/0"]);
        proc_entry("77", "obs", &["/dev/video12"]);
        std::fs::create_dir_all(root.join("self")).unwrap();
        std::fs::create_dir_all(root.join("999")).unwrap();
        let users = scan_v4l2_users(&root, &V4L2_SKIP);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(users, vec![V4l2User { pid: 77, name: "obs".into() }, V4l2User { pid: 123, name: "cheese".into() }]);
        assert!(scan_v4l2_users(Path::new("/nonexistent-proc"), &V4L2_SKIP).is_empty());
    }

    #[test]
    fn direct_camera_users_merge_without_duplicating_a_pid() {
        let mic = PrivacyUser { kind: PrivacyKind::Microphone, app: "Discord".into(), pid: Some(4242), node_ids: vec![210] };
        let cam = PrivacyUser { kind: PrivacyKind::Camera, app: "Firefox".into(), pid: Some(4100), node_ids: vec![220] };
        let direct = [V4l2User { pid: 4100, name: "firefox".into() }, V4l2User { pid: 4242, name: "discord".into() }];
        let merged = merge_direct_camera(&[mic.clone(), cam.clone()], &direct);
        let discord = PrivacyUser { kind: PrivacyKind::Camera, app: "Discord".into(), pid: Some(4242), node_ids: vec![] };
        assert_eq!(merged, vec![mic, cam, discord]);
        assert_eq!(PrivacyKind::Camera.what(), "Camera");
        assert_eq!((PrivacyKind::Microphone.icon(), PrivacyKind::Camera.icon()), ("privacy-mic", "privacy-camera"));
        let svg = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icons/familiar/privacy-camera.svg"));
        assert!(svg.contains(r#"viewBox="0 0 24 24""#) && svg.contains("#F2F4F8"));
    }
}
