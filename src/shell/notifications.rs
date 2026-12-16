//! Spatil's org.freedesktop.Notifications 1.2 server: owns the name, forwards Notify, emits the signals.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use calloop::channel::Sender;
use futures_util::stream::StreamExt;
use zbus::fdo::{DBusProxy, NameOwnerChangedStream, RequestNameFlags, RequestNameReply};
use zbus::names::BusName;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, interface};

pub const NAME: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";
const SPEC_VERSION: &str = "1.2";
pub const CAPABILITIES: [&str; 3] = ["actions", "body", "body-markup"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
    Undefined = 4,
}

/// An app icon decoded on the worker, ready to upload like a tray pixmap.
#[derive(Debug, Clone, PartialEq)]
pub struct IconPixmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Looks an icon name or path up in the theme and decodes it.
pub type IconLoader = fn(&str) -> Option<IconPixmap>;

/// A Notify call, resolved on the worker: the display name, the stack key and the icon to look up.
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    pub id: u32,
    /// The id was live and is being replaced in place.
    pub replaced: bool,
    pub app: String,
    pub app_key: String,
    /// A theme icon name or an absolute path.
    pub icon: Option<String>,
    pub pixmap: Option<IconPixmap>,
    pub summary: String,
    /// Raw body markup.
    pub body: String,
    /// Flat `[key, label, …]`, as sent.
    pub actions: Vec<String>,
    pub urgency: u8,
    pub resident: bool,
    pub transient: bool,
    pub expire_timeout: i32,
    pub arrived_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NotifyEvent {
    /// Spatil owns the name: Alerts is live.
    Owner,
    /// Someone else owns it (their process name), or nobody may: Alerts shows the absent state.
    Absent(Option<String>),
    Notify(Incoming),
    /// CloseNotification: the signal (reason 3) is already sent; drop it without another.
    Closed(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum NotifyRequest {
    Closed { ids: Vec<u32>, reason: CloseReason },
    /// ActivationToken (when minted), ActionInvoked, then NotificationClosed(2) when `close`.
    Invoke { id: u32, key: String, token: Option<String>, close: bool },
    /// Take the name (ReplaceExisting) or let it go ("Use my own shell instead").
    Claim(bool),
    /// Spatil's own notice, with an id from the same pool as the bus's.
    Post { summary: String, body: String },
}

/// The Alerts absent-state line.
pub fn absent_line(owner: Option<&str>) -> String {
    match owner {
        Some(name) => format!("Notifications are handled by {name}"),
        None => "Notifications are unavailable".to_string(),
    }
}

/// Ids are allocated here so Notify answers without a round trip to the compositor.
#[derive(Debug, Default)]
pub struct Ids {
    next: u32,
    live: HashSet<u32>,
}

impl Ids {
    /// A live `replaces_id` is reused; anything else gets a fresh id. Returns (id, replaced).
    pub fn allocate(&mut self, replaces: u32) -> (u32, bool) {
        if replaces != 0 && self.live.contains(&replaces) {
            return (replaces, true);
        }
        loop {
            self.next = self.next.wrapping_add(1);
            if self.next != 0 && !self.live.contains(&self.next) {
                self.live.insert(self.next);
                return (self.next, false);
            }
        }
    }

    pub fn release(&mut self, id: u32) -> bool {
        self.live.remove(&id)
    }

    pub fn is_live(&self, id: u32) -> bool {
        self.live.contains(&id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hints {
    pub urgency: u8,
    pub resident: bool,
    pub transient: bool,
    pub desktop_entry: Option<String>,
}

impl Default for Hints {
    fn default() -> Self {
        Self { urgency: 1, resident: false, transient: false, desktop_entry: None }
    }
}

fn unwrap_variant<'a>(v: &'a Value<'a>) -> &'a Value<'a> {
    match v {
        Value::Value(inner) => unwrap_variant(inner),
        other => other,
    }
}

fn int_of(v: &Value) -> Option<i64> {
    Some(match unwrap_variant(v) {
        Value::U8(x) => *x as i64,
        Value::I16(x) => *x as i64,
        Value::U16(x) => *x as i64,
        Value::I32(x) => *x as i64,
        Value::U32(x) => *x as i64,
        Value::I64(x) => *x,
        Value::U64(x) => *x as i64,
        _ => return None,
    })
}

fn bool_of(v: &Value) -> Option<bool> {
    match unwrap_variant(v) {
        Value::Bool(b) => Some(*b),
        other => int_of(other).map(|i| i != 0),
    }
}

/// Reads the hints Spatil uses, leniently: some clients send urgency as an int and booleans as ints.
pub fn parse_hints(hints: &HashMap<String, OwnedValue>) -> Hints {
    let mut out = Hints::default();
    if let Some(u) = hints.get("urgency").and_then(|v| int_of(v)) {
        out.urgency = u.clamp(0, 2) as u8;
    }
    out.resident = hints.get("resident").and_then(|v| bool_of(v)).unwrap_or(false);
    out.transient = hints.get("transient").and_then(|v| bool_of(v)).unwrap_or(false);
    out.desktop_entry = hints.get("desktop-entry").and_then(|v| match unwrap_variant(v) {
        Value::Str(s) if !s.trim().is_empty() => Some(s.trim().trim_end_matches(".desktop").to_string()),
        _ => None,
    });
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopEntry {
    pub name: Option<String>,
    pub icon: Option<String>,
}

/// `Name` (localised for `locale` when the file has it) and `Icon` from the `[Desktop Entry]` group.
pub fn parse_desktop_entry(text: &str, locale: Option<&str>) -> DesktopEntry {
    let wanted: Vec<String> = locale
        .map(|l| l.split(['.', '@']).next().unwrap_or(l))
        .filter(|l| !l.is_empty() && *l != "C" && *l != "POSIX")
        .map(|l| {
            let mut keys = vec![format!("Name[{l}]")];
            if let Some((lang, _)) = l.split_once('_') {
                keys.push(format!("Name[{lang}]"));
            }
            keys
        })
        .unwrap_or_default();
    let mut in_group = false;
    let mut name = None;
    let mut localised: Option<(usize, String)> = None;
    let mut icon = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
            continue;
        }
        if !in_group || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        if value.is_empty() {
            continue;
        }
        if key == "Name" {
            name = Some(value.to_string());
        } else if key == "Icon" {
            icon = Some(value.to_string());
        } else if let Some(rank) = wanted.iter().position(|k| k == key)
            && localised.as_ref().is_none_or(|(r, _)| rank < *r)
        {
            localised = Some((rank, value.to_string()));
        }
    }
    DesktopEntry { name: localised.map(|(_, v)| v).or(name), icon }
}

/// Where `<id>.desktop` may live: `$XDG_DATA_HOME`, then each of `$XDG_DATA_DIRS`.
pub fn desktop_file_candidates(id: &str, data_home: Option<&Path>, data_dirs: &str) -> Vec<PathBuf> {
    let id = id.trim_end_matches(".desktop");
    if id.is_empty() || id.contains('/') {
        return Vec::new();
    }
    let dirs = if data_dirs.trim().is_empty() { "/usr/local/share:/usr/share" } else { data_dirs };
    data_home
        .map(Path::to_path_buf)
        .into_iter()
        .chain(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from))
        .map(|d| d.join("applications").join(format!("{id}.desktop")))
        .collect()
}

/// `app_icon` as a theme name or an absolute path; `file://` URIs are decoded.
pub fn normalize_icon(app_icon: &str) -> Option<String> {
    let icon = app_icon.trim();
    if icon.is_empty() {
        return None;
    }
    let Some(path) = icon.strip_prefix("file://") else { return Some(icon.to_string()) };
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = path.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// (display name, stack key, icon): app_name, else the desktop entry's Name; app_icon, else its Icon.
pub fn resolve_app(app_name: &str, app_icon: &str, desktop_entry: Option<&str>, entry: Option<&DesktopEntry>) -> (String, String, Option<String>) {
    let app = Some(app_name.trim())
        .filter(|a| !a.is_empty())
        .map(str::to_string)
        .or_else(|| entry.and_then(|e| e.name.clone()))
        .or_else(|| desktop_entry.map(|d| d.rsplit('.').next().unwrap_or(d).to_string()))
        .unwrap_or_else(|| "Notification".to_string());
    let key = desktop_entry.map(str::to_string).unwrap_or_else(|| app.clone()).to_lowercase();
    let icon = normalize_icon(app_icon).or_else(|| entry.and_then(|e| e.icon.clone()));
    (app, key, icon)
}

fn load_desktop_entry(id: &str, locale: Option<&str>) -> Option<DesktopEntry> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let mut ids = vec![id.to_string()];
    if id.to_lowercase() != id {
        ids.push(id.to_lowercase());
    }
    ids.iter()
        .flat_map(|id| desktop_file_candidates(id, home.as_deref(), &dirs))
        .find_map(|path| std::fs::read_to_string(path).ok())
        .map(|text| parse_desktop_entry(&text, locale))
}

fn locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

struct Shared {
    ids: Mutex<Ids>,
    owner: AtomicBool,
    wanted: AtomicBool,
}

struct Server {
    shared: Arc<Shared>,
    events: Sender<NotifyEvent>,
    locale: Option<String>,
    entries: Mutex<HashMap<String, DesktopEntry>>,
    icons: IconLoader,
    pixmaps: Mutex<HashMap<String, Option<IconPixmap>>>,
}

impl Server {
    fn entry(&self, id: &str) -> Option<DesktopEntry> {
        let mut cache = self.entries.lock().ok()?;
        if let Some(hit) = cache.get(id) {
            return Some(hit.clone());
        }
        let found = load_desktop_entry(id, self.locale.as_deref())?;
        cache.insert(id.to_string(), found.clone());
        Some(found)
    }

    fn pixmap(&self, icon: &str) -> Option<IconPixmap> {
        let mut cache = self.pixmaps.lock().ok()?;
        cache.entry(icon.to_string()).or_insert_with(|| (self.icons)(icon)).clone()
    }
}

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> zbus::fdo::Result<u32> {
        if !self.shared.owner.load(Ordering::SeqCst) {
            return Err(zbus::fdo::Error::Failed("Spatil is not the notification server".into()));
        }
        let hints = parse_hints(&hints);
        let entry = hints.desktop_entry.as_deref().and_then(|d| self.entry(d));
        let (app, app_key, icon) = resolve_app(&app_name, &app_icon, hints.desktop_entry.as_deref(), entry.as_ref());
        let pixmap = icon.as_deref().and_then(|i| self.pixmap(i));
        let (id, replaced) = self.shared.ids.lock().map_err(|_| zbus::fdo::Error::Failed("poisoned".into()))?.allocate(replaces_id);
        let incoming = Incoming {
            id,
            replaced,
            app,
            app_key,
            icon,
            pixmap,
            summary,
            body,
            actions,
            urgency: hints.urgency,
            resident: hints.resident,
            transient: hints.transient,
            expire_timeout,
            arrived_ms: now_ms(),
        };
        let _ = self.events.send(NotifyEvent::Notify(incoming));
        Ok(id)
    }

    async fn close_notification(&self, id: u32, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        let released = self.shared.ids.lock().is_ok_and(|mut ids| ids.release(id));
        // The spec asks for an error on an unknown id; mako and dunst answer quietly, and so do we.
        if released {
            let _ = self.events.send(NotifyEvent::Closed(id));
            let _ = Self::notification_closed(&emitter, id, CloseReason::Closed as u32).await;
        }
    }

    fn get_capabilities(&self) -> Vec<String> {
        CAPABILITIES.iter().map(|c| c.to_string()).collect()
    }

    #[zbus(out_args("name", "vendor", "version", "spec_version"))]
    fn get_server_information(&self) -> (String, String, String, String) {
        ("Spatil".into(), "Spatil".into(), env!("CARGO_PKG_VERSION").into(), SPEC_VERSION.into())
    }

    #[zbus(signal)]
    async fn notification_closed(emitter: &SignalEmitter<'_>, id: u32, reason: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(emitter: &SignalEmitter<'_>, id: u32, action_key: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn activation_token(emitter: &SignalEmitter<'_>, id: u32, activation_token: &str) -> zbus::Result<()>;
}

/// Starts `spatil-notify`. With `claim` false (nested, or "Use my own shell") the name is only watched.
pub fn spawn(events: Sender<NotifyEvent>, claim: bool, icons: IconLoader) -> Option<std::sync::mpsc::Sender<NotifyRequest>> {
    let (requests, incoming) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("spatil-notify".into())
        .spawn(move || run(events, incoming, claim, icons))
        .map_err(|err| tracing::warn!("could not start the notifications thread: {err}"))
        .ok()?;
    Some(requests)
}

fn run(events: Sender<NotifyEvent>, requests: Receiver<NotifyRequest>, claim: bool, icons: IconLoader) {
    let Some((connection, dbus, shared, owners)) = pollster::block_on(setup(&events, claim, icons)) else {
        let _ = events.send(NotifyEvent::Absent(None));
        return;
    };
    {
        let (connection, shared, events) = (connection.clone(), shared.clone(), events.clone());
        let _ = std::thread::Builder::new().name("spatil-notify-rpc".into()).spawn(move || {
            while let Ok(request) = requests.recv() {
                pollster::block_on(handle(&connection, &shared, &events, request));
            }
        });
    }
    // The owner stream gets its own thread so it is always drained while `settle` awaits replies.
    let (changed, owner_changes) = std::sync::mpsc::channel();
    {
        let (connection, shared) = (connection.clone(), shared.clone());
        let _ = std::thread::Builder::new().name("spatil-notify-watch".into()).spawn(move || {
            if let Some(owners) = owners {
                pollster::block_on(watch_owner(&connection, owners, &shared, changed));
            }
        });
    }
    pollster::block_on(settle(&connection, &dbus, &shared, &events));
    while owner_changes.recv().is_ok() {
        while owner_changes.try_recv().is_ok() {}
        pollster::block_on(settle(&connection, &dbus, &shared, &events));
    }
}

async fn setup(events: &Sender<NotifyEvent>, claim: bool, icons: IconLoader) -> Option<(Connection, DBusProxy<'static>, Arc<Shared>, Option<NameOwnerChangedStream>)> {
    let connection = Connection::session()
        .await
        .map_err(|err| tracing::info!("no session bus ({err}); notifications are unavailable"))
        .ok()?;
    let shared = Arc::new(Shared { ids: Mutex::new(Ids::default()), owner: AtomicBool::new(false), wanted: AtomicBool::new(claim) });
    let server = Server {
        shared: shared.clone(),
        events: events.clone(),
        locale: locale(),
        entries: Mutex::new(HashMap::new()),
        icons,
        pixmaps: Mutex::new(HashMap::new()),
    };
    connection.object_server().at(PATH, server).await.map_err(|err| tracing::warn!("could not serve {PATH}: {err}")).ok()?;
    let dbus = DBusProxy::new(&connection).await.map_err(|err| tracing::warn!("no bus daemon proxy: {err}")).ok()?;
    let owners = dbus
        .receive_name_owner_changed_with_args(&[(0, NAME)])
        .await
        .map_err(|err| tracing::warn!("cannot follow {NAME}'s owner: {err}"))
        .ok();
    Some((connection, dbus, shared, owners))
}

async fn watch_owner(connection: &Connection, mut owners: NameOwnerChangedStream, shared: &Shared, changed: std::sync::mpsc::Sender<()>) {
    while let Some(change) = owners.next().await {
        let Ok(args) = change.args() else { continue };
        let ours = connection.unique_name().is_some_and(|u| args.new_owner().as_ref().is_some_and(|n| n == u));
        if !ours {
            shared.owner.store(false, Ordering::SeqCst);
            if changed.send(()).is_err() {
                return;
            }
        }
    }
}

/// Claims the name when wanted, else (or when it is held) reports who has it.
async fn settle(connection: &Connection, dbus: &DBusProxy<'_>, shared: &Shared, events: &Sender<NotifyEvent>) {
    if shared.wanted.load(Ordering::SeqCst) && !shared.owner.load(Ordering::SeqCst) {
        let flags = RequestNameFlags::ReplaceExisting | RequestNameFlags::DoNotQueue;
        match connection.request_name_with_flags(NAME, flags).await {
            Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
                tracing::info!("owning {NAME}: Spatil is this session's notification server");
                shared.owner.store(true, Ordering::SeqCst);
                let _ = events.send(NotifyEvent::Owner);
                return;
            }
            Ok(reply) => tracing::debug!("{NAME} request: {reply:?}"),
            Err(err) => tracing::warn!("could not request {NAME}: {err}"),
        }
    }
    if shared.owner.load(Ordering::SeqCst) {
        return;
    }
    let owner = owner_process(dbus).await;
    match &owner {
        Some(name) => tracing::info!("{NAME} is held by {name}; Alerts stays in its absent state"),
        None => tracing::info!("{NAME} is not ours; notifications are unavailable"),
    }
    let _ = events.send(NotifyEvent::Absent(owner));
}

async fn owner_process(dbus: &DBusProxy<'_>) -> Option<String> {
    let name = BusName::try_from(NAME).ok()?;
    let unique = dbus.get_name_owner(name).await.ok()?;
    let pid = dbus.get_connection_unix_process_id(BusName::Unique(unique.into_inner())).await.ok()?;
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(comm.trim().to_string()).filter(|c| !c.is_empty())
}

/// A notice from Spatil itself, as a Notify from app "Spatil" would arrive.
pub fn own_notice(id: u32, summary: String, body: String, arrived_ms: u64) -> Incoming {
    Incoming {
        id,
        replaced: false,
        app: "Spatil".to_string(),
        app_key: "spatil".to_string(),
        icon: None,
        pixmap: None,
        summary,
        body,
        actions: Vec::new(),
        urgency: 1,
        resident: false,
        transient: false,
        expire_timeout: -1,
        arrived_ms,
    }
}

async fn handle(connection: &Connection, shared: &Shared, events: &Sender<NotifyEvent>, request: NotifyRequest) {
    if let NotifyRequest::Post { summary, body } = request {
        let Ok((id, _)) = shared.ids.lock().map(|mut ids| ids.allocate(0)) else { return };
        let _ = events.send(NotifyEvent::Notify(own_notice(id, summary, body, now_ms())));
        return;
    }
    let Ok(emitter) = SignalEmitter::new(connection, PATH) else { return };
    let release = |id| shared.ids.lock().is_ok_and(|mut ids| ids.release(id));
    match request {
        NotifyRequest::Closed { ids, reason } => {
            for id in ids {
                if release(id) {
                    let _ = Server::notification_closed(&emitter, id, reason as u32).await;
                }
            }
        }
        NotifyRequest::Invoke { id, key, token, close } => {
            if !shared.ids.lock().is_ok_and(|ids| ids.is_live(id)) {
                return;
            }
            if let Some(token) = token {
                let _ = Server::activation_token(&emitter, id, &token).await;
            }
            let _ = Server::action_invoked(&emitter, id, &key).await;
            if close && release(id) {
                let _ = Server::notification_closed(&emitter, id, CloseReason::Dismissed as u32).await;
            }
        }
        NotifyRequest::Post { .. } => {}
        NotifyRequest::Claim(want) => {
            shared.wanted.store(want, Ordering::SeqCst);
            if !want && shared.owner.swap(false, Ordering::SeqCst) {
                let _ = connection.release_name(NAME).await;
            }
            if let Ok(dbus) = DBusProxy::new(connection).await {
                settle(connection, &dbus, shared, events).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hints(pairs: Vec<(&str, Value<'static>)>) -> HashMap<String, OwnedValue> {
        pairs.into_iter().map(|(k, v)| (k.to_string(), OwnedValue::try_from(v).unwrap())).collect()
    }

    #[test]
    fn ids_reuse_a_live_replaces_id_only() {
        let mut ids = Ids::default();
        assert_eq!(ids.allocate(0), (1, false));
        assert_eq!(ids.allocate(0), (2, false));
        assert_eq!(ids.allocate(1), (1, true), "a live id is replaced in place");
        assert!(ids.release(1));
        assert!(!ids.release(1));
        assert_eq!(ids.allocate(1), (3, false), "a closed id gets a fresh one");
        assert_eq!(ids.allocate(77), (4, false), "an id never handed out gets a fresh one");
    }

    #[test]
    fn ids_skip_zero_and_live_ones_on_wrap() {
        let mut ids = Ids { next: u32::MAX - 1, live: HashSet::from([1]) };
        assert_eq!(ids.allocate(0), (u32::MAX, false));
        assert_eq!(ids.allocate(0), (2, false));
    }

    #[test]
    fn hints_are_read_leniently() {
        let h = parse_hints(&hints(vec![
            ("urgency", Value::U8(2)),
            ("resident", Value::Bool(true)),
            ("transient", Value::I32(1)),
            ("desktop-entry", Value::from("org.gnome.Nautilus.desktop")),
            ("image-path", Value::from("/x.png")),
        ]));
        assert_eq!(h, Hints { urgency: 2, resident: true, transient: true, desktop_entry: Some("org.gnome.Nautilus".into()) });
        assert_eq!(parse_hints(&hints(vec![("urgency", Value::I32(7))])).urgency, 2);
        assert_eq!(parse_hints(&HashMap::new()), Hints::default());
        assert_eq!(parse_hints(&hints(vec![("desktop-entry", Value::from("  "))])).desktop_entry, None);
    }

    const FIREFOX: &str = "\
[Desktop Entry]
Version=1.0
Name=Firefox
Name[de]=Firefox-Browser
Name[pt_BR]=Navegador Firefox
# Name=Commented
Icon=firefox

[Desktop Action new-window]
Name=New Window
Icon=window-new
";

    #[test]
    fn desktop_entries_give_name_and_icon() {
        assert_eq!(parse_desktop_entry(FIREFOX, None), DesktopEntry { name: Some("Firefox".into()), icon: Some("firefox".into()) });
        assert_eq!(parse_desktop_entry(FIREFOX, Some("de_DE.UTF-8")).name.as_deref(), Some("Firefox-Browser"));
        assert_eq!(parse_desktop_entry(FIREFOX, Some("pt_BR.UTF-8")).name.as_deref(), Some("Navegador Firefox"));
        assert_eq!(parse_desktop_entry(FIREFOX, Some("C")).name.as_deref(), Some("Firefox"));
        assert_eq!(parse_desktop_entry("[Other]\nName=X", None), DesktopEntry::default());
    }

    #[test]
    fn desktop_files_are_searched_in_xdg_order() {
        let c = desktop_file_candidates("firefox.desktop", Some(Path::new("/home/u/.local/share")), "/usr/local/share:/usr/share");
        assert_eq!(
            c,
            [
                PathBuf::from("/home/u/.local/share/applications/firefox.desktop"),
                PathBuf::from("/usr/local/share/applications/firefox.desktop"),
                PathBuf::from("/usr/share/applications/firefox.desktop"),
            ]
        );
        assert_eq!(desktop_file_candidates("x", None, "").len(), 2, "XDG_DATA_DIRS defaults");
        assert!(desktop_file_candidates("../etc/passwd", None, "").is_empty());
    }

    #[test]
    fn app_name_and_icon_resolution() {
        let entry = DesktopEntry { name: Some("Files".into()), icon: Some("org.gnome.Nautilus".into()) };
        assert_eq!(
            resolve_app("", "", Some("org.gnome.Nautilus"), Some(&entry)),
            ("Files".into(), "org.gnome.nautilus".into(), Some("org.gnome.Nautilus".into()))
        );
        assert_eq!(
            resolve_app("notify-send", "dialog-warning", None, None),
            ("notify-send".into(), "notify-send".into(), Some("dialog-warning".into()))
        );
        assert_eq!(resolve_app("", "", Some("org.example.Chat"), None).0, "Chat");
        assert_eq!(resolve_app(" ", "", None, None).0, "Notification");
        assert_eq!(normalize_icon("file:///tmp/my%20icon.png").as_deref(), Some("/tmp/my icon.png"));
        assert_eq!(normalize_icon("  "), None);
    }

    #[test]
    fn absent_lines() {
        assert_eq!(absent_line(Some("mako")), "Notifications are handled by mako");
        assert_eq!(absent_line(None), "Notifications are unavailable");
    }
}
