//! evolution-data-server, the first calendar provider: sources, calendar views and their events.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Waker};

use calloop::channel::Sender;
use futures_util::future::{Either, poll_fn, select};
use futures_util::stream::StreamExt;
use zbus::message::Type as MessageType;
use zbus::proxy::CacheProperties;
use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, MatchRule, Message, MessageStream, proxy};

use super::ical::{self, Event, Zone};
use super::{CalRequest, DAY, Date, Instance, ItemKey, Items, ProviderId, ProviderState, ProviderUpdate, RequestInbox};

const SOURCES_PREFIX: &str = "org.gnome.evolution.dataserver.Sources";
const CALENDAR_PREFIX: &str = "org.gnome.evolution.dataserver.Calendar";
const SOURCES_PATH: &str = "/org/gnome/evolution/dataserver/SourceManager";
const SOURCE_IFACE: &str = "org.gnome.evolution.dataserver.Source";
const VIEW_IFACE: &str = "org.gnome.evolution.dataserver.CalendarView";
const VTIMEZONE_HORIZON: i32 = 2100;
const EDS_NAMESPACE: &str = "org.gnome.evolution.dataserver";
const MAX_QUEUED: usize = 1024;

// ---- Pure helpers ----

fn utc_stamp(t: i64) -> String {
    let (y, m, d) = ical::date_of(t);
    let s = t.rem_euclid(DAY);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", s / 3600, s % 3600 / 60, s % 60)
}

/// The EDS s-expression for instances overlapping any of `windows` (UTC seconds).
pub fn range_sexp(windows: &[(i64, i64)]) -> String {
    let terms: Vec<String> = windows
        .iter()
        .map(|(a, b)| format!("(occur-in-time-range? (make-time \"{}\") (make-time \"{}\"))", utc_stamp(*a), utc_stamp(*b)))
        .collect();
    match terms.as_slice() {
        [one] => one.clone(),
        _ => format!("(or {})", terms.join(" ")),
    }
}

/// The highest-versioned `<prefix><N>` among bus names (Sources5, Calendar8, …).
pub fn pick_service(names: &[String], prefix: &str) -> Option<String> {
    names
        .iter()
        .filter_map(|n| {
            let v = n.strip_prefix(prefix)?;
            (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())).then(|| (v.parse::<u32>().ok(), n))
        })
        .max_by_key(|(v, _)| *v)
        .map(|(_, n)| n.clone())
}

pub type Keyfile = HashMap<String, HashMap<String, String>>;

pub fn parse_keyfile(data: &str) -> Keyfile {
    let mut out: Keyfile = HashMap::new();
    let mut section = String::new();
    for line in data.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_string();
            out.entry(section.clone()).or_default();
        } else if let Some((k, v)) = line.split_once('=') {
            out.entry(section.clone()).or_default().insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

/// The UIDs of calendars to show: a [Calendar] section, not deselected, and enabled along the
/// whole parent chain (a collection's CalendarEnabled=false disables its calendars).
pub fn calendar_sources(sources: &[(String, String)]) -> Vec<String> {
    fn flag(kf: &Keyfile, section: &str, key: &str) -> Option<bool> {
        kf.get(section).and_then(|s| s.get(key)).map(|v| v != "false")
    }
    fn enabled<'a>(files: &'a HashMap<&'a str, Keyfile>, mut uid: &'a str) -> bool {
        for _ in 0..16 {
            let Some(kf) = files.get(uid) else { return true };
            if flag(kf, "Data Source", "Enabled") == Some(false) || flag(kf, "Collection", "CalendarEnabled") == Some(false) {
                return false;
            }
            match kf.get("Data Source").and_then(|s| s.get("Parent")).filter(|p| !p.is_empty()) {
                Some(parent) => uid = parent,
                None => return true,
            }
        }
        true
    }
    let files: HashMap<&str, Keyfile> = sources.iter().map(|(uid, data)| (uid.as_str(), parse_keyfile(data))).collect();
    let mut out: Vec<String> = sources
        .iter()
        .filter(|(uid, _)| {
            let kf = &files[uid.as_str()];
            kf.contains_key("Calendar") && flag(kf, "Calendar", "Selected") != Some(false) && enabled(&files, uid)
        })
        .map(|(uid, _)| uid.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// An ObjectsRemoved id: `<uid>[\n<rid>]`.
pub fn removed_id(id: &str) -> (String, String) {
    match id.split_once('\n') {
        Some((uid, rid)) => (uid.to_string(), rid.trim().to_string()),
        None => (id.to_string(), String::new()),
    }
}

/// One EDS calendar's instances overlapping `windows` (local wall seconds).
pub fn instances(source: &str, events: &[Event], zones: &HashMap<String, Zone>, local: &Zone, windows: &[(i64, i64)]) -> Vec<Instance> {
    let (Some(from), Some(to)) = (windows.iter().map(|w| w.0).min(), windows.iter().map(|w| w.1).max()) else {
        return Vec::new();
    };
    ical::expand(events, zones, local, from, to)
        .into_iter()
        .filter(|o| windows.iter().any(|&(a, b)| o.start < b && (o.end > a || o.start >= a)))
        .map(|o| {
            let ev = &events[o.index];
            Instance {
                key: ItemKey { provider: ProviderId::Eds, source: source.to_string(), uid: ev.uid.clone() },
                start: o.start,
                end: o.end,
                all_day: o.all_day,
                title: super::one_line(&ev.summary),
                location: ev.location.as_deref().map(super::one_line).filter(|l| !l.is_empty()),
                link: super::meeting_link(ev.url.as_deref(), ev.location.as_deref(), ev.description.as_deref()),
            }
        })
        .collect()
}

// ---- Worker ----

#[proxy(
    interface = "org.gnome.evolution.dataserver.CalendarFactory",
    default_path = "/org/gnome/evolution/dataserver/CalendarFactory",
    gen_blocking = false
)]
trait CalendarFactory {
    fn open_calendar(&self, source_uid: &str) -> zbus::Result<(String, String)>;
}

#[proxy(interface = "org.gnome.evolution.dataserver.Calendar", gen_blocking = false)]
trait EdsCalendar {
    fn open(&self) -> zbus::Result<Vec<String>>;
    fn get_object_list(&self, query: &str) -> zbus::Result<Vec<String>>;
    fn get_view(&self, query: &str) -> zbus::Result<OwnedObjectPath>;
    fn get_timezone(&self, tz_id: &str) -> zbus::Result<String>;
}

#[proxy(interface = "org.gnome.evolution.dataserver.CalendarView", gen_blocking = false)]
trait CalendarView {
    fn set_flags(&self, flags: u32) -> zbus::Result<()>;
    fn start(&self) -> zbus::Result<()>;
    fn dispose(&self) -> zbus::Result<()>;
}

/// Starts the EDS provider (threads `spatil-calendar-eds` and `spatil-calendar-eds-rx`).
pub fn spawn(events: Sender<ProviderUpdate>) -> Option<mpsc::Sender<CalRequest>> {
    let (requests, inbox) = RequestInbox::bridge("spatil-calendar-eds-rx")?;
    std::thread::Builder::new()
        .name("spatil-calendar-eds".into())
        .spawn(move || pollster::block_on(run(events, inbox)))
        .map_err(|err| tracing::warn!("could not start the calendar thread: {err}"))
        .ok()?;
    Some(requests)
}

fn send(events: &Sender<ProviderUpdate>, state: ProviderState) {
    let _ = events.send(ProviderUpdate { provider: ProviderId::Eds, state });
}

/// Every signal subscription, drained continuously into `queue`, so a full stream never stops
/// zbus reading the socket while the worker awaits a method reply.
#[derive(Default)]
struct Signals {
    /// Keyed "sources", "owners", a backend bus name, or "owner:<bus>".
    streams: Vec<(String, MessageStream)>,
    next: usize,
    queue: VecDeque<Message>,
    drain: Option<Waker>,
    reader: Option<Waker>,
}

type Shared = Rc<RefCell<Signals>>;

impl Signals {
    fn poll_streams(&mut self, cx: &mut Context<'_>) -> Poll<Message> {
        self.drain = Some(cx.waker().clone());
        let n = self.streams.len();
        for k in 0..n {
            let i = (self.next + k) % n;
            loop {
                match self.streams[i].1.poll_next_unpin(cx) {
                    Poll::Ready(Some(Ok(msg))) => {
                        self.next = i + 1;
                        return Poll::Ready(msg);
                    }
                    Poll::Ready(Some(Err(err))) => tracing::debug!("calendar: unreadable message: {err}"),
                    Poll::Ready(None) | Poll::Pending => break,
                }
            }
        }
        Poll::Pending
    }

    fn add(&mut self, key: String, stream: MessageStream) {
        self.streams.push((key, stream));
        if let Some(w) = self.drain.take() {
            w.wake();
        }
    }

    fn has(&self, key: &str) -> bool {
        self.streams.iter().any(|(k, _)| k == key)
    }
}

async fn drain(signals: Shared) {
    loop {
        let msg = poll_fn(|cx| signals.borrow_mut().poll_streams(cx)).await;
        let mut s = signals.borrow_mut();
        s.queue.push_back(msg);
        if let Some(w) = s.reader.take() {
            w.wake();
        }
    }
}

async fn next_signal(signals: &Shared) -> Message {
    poll_fn(|cx| {
        let mut s = signals.borrow_mut();
        match s.queue.pop_front() {
            Some(msg) => Poll::Ready(msg),
            None => {
                s.reader = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    })
    .await
}

async fn subscribe(conn: &Connection, rule: zbus::Result<MatchRule<'static>>) -> zbus::Result<MessageStream> {
    MessageStream::for_match_rule(rule?, conn, Some(MAX_QUEUED)).await
}

struct Cal {
    uid: String,
    bus: String,
    path: OwnedObjectPath,
    view: Option<OwnedObjectPath>,
    objects: HashMap<(String, String), Event>,
    vtimezones: HashMap<String, ical::Component>,
    zones: HashMap<String, Zone>,
    missing: HashSet<String>,
}

impl Cal {
    fn add(&mut self, text: &str) {
        let (events, zones) = ical::parse_calendar(text);
        self.vtimezones.extend(zones);
        for ev in events {
            self.objects.insert((ev.uid.clone(), ev.rid.clone()), ev);
        }
    }

    fn remove(&mut self, id: &str) {
        let (uid, rid) = removed_id(id);
        if rid.is_empty() {
            self.objects.retain(|(u, _), _| *u != uid);
        } else {
            self.objects.remove(&(uid, rid));
        }
    }
}

struct Worker {
    conn: Connection,
    signals: Shared,
    sources: String,
    factory: String,
    local: Zone,
    range: (Date, (i32, u32)),
    cals: Vec<Cal>,
    sources_dirty: bool,
    /// The source registry has no owner: Absent until it comes back.
    registry_gone: bool,
    last: Option<Vec<Instance>>,
    events: Sender<ProviderUpdate>,
}

async fn run(events: Sender<ProviderUpdate>, inbox: Arc<RequestInbox>) {
    let absent = |why: String| {
        tracing::info!("calendar: {why}; evolution-data-server events are unavailable");
        send(&events, ProviderState::Absent);
    };
    let conn = match Connection::session().await {
        Ok(c) => c,
        Err(err) => return absent(format!("no session bus ({err})")),
    };
    let Some((sources, factory)) = discover(&conn).await else {
        return absent("no evolution-data-server on the session bus".into());
    };
    let signals: Shared = Rc::default();
    let rules = [
        ("sources", MatchRule::builder().msg_type(MessageType::Signal).path_namespace(SOURCES_PATH)),
        (
            "owners",
            MatchRule::builder()
                .msg_type(MessageType::Signal)
                .sender("org.freedesktop.DBus")
                .and_then(|b| b.member("NameOwnerChanged"))
                .and_then(|b| b.arg0ns(EDS_NAMESPACE)),
        ),
    ];
    for (key, rule) in rules {
        match subscribe(&conn, rule.map(|b| b.build())).await {
            Ok(stream) => signals.borrow_mut().add(key.into(), stream),
            Err(err) => return absent(format!("cannot watch evolution-data-server ({err})")),
        }
    }
    let today = ical::date_of(super::local_now());
    let mut w = Worker {
        conn,
        signals: signals.clone(),
        sources,
        factory,
        local: Zone::local(),
        range: (today, (today.0, today.1)),
        cals: Vec::new(),
        sources_dirty: true,
        registry_gone: false,
        last: None,
        events: events.clone(),
    };
    let queue = signals.clone();
    let worker = async move {
        loop {
            if w.sources_dirty {
                w.sources_dirty = false;
                w.reload_sources().await;
            }
            w.emit();
            let next = match select(std::pin::pin!(inbox.next()), std::pin::pin!(next_signal(&queue))).await {
                Either::Left((request, _)) => Either::Left(request),
                Either::Right((msg, _)) => Either::Right(msg),
            };
            match next {
                Either::Left(Some(request)) => w.request(request).await,
                Either::Left(None) => break,
                Either::Right(msg) => w.message(&msg).await,
            }
            loop {
                let queued = queue.borrow_mut().queue.pop_front();
                let Some(msg) = queued else { break };
                w.message(&msg).await;
            }
        }
    };
    select(std::pin::pin!(drain(signals)), std::pin::pin!(worker)).await;
}

async fn discover(conn: &Connection) -> Option<(String, String)> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await.ok()?;
    let mut names: Vec<String> = dbus.list_activatable_names().await.unwrap_or_default().into_iter().map(|n| n.to_string()).collect();
    names.extend(dbus.list_names().await.unwrap_or_default().into_iter().map(|n| n.to_string()));
    Some((pick_service(&names, SOURCES_PREFIX)?, pick_service(&names, CALENDAR_PREFIX)?))
}

impl Worker {
    fn sexp(&self) -> String {
        let utc: Vec<(i64, i64)> = super::windows(self.range.0, self.range.1)
            .iter()
            // A day of slack each side: EDS judges floating and all-day events in its own zone.
            .map(|&(a, b)| (self.local.from_local(a) - DAY, self.local.from_local(b) + DAY))
            .collect();
        range_sexp(&utc)
    }

    /// View signals from one backend bus, plus its NameOwnerChanged when the name is outside the EDS namespace.
    async fn watch_backend(&self, bus: &str) {
        if self.signals.borrow().has(bus) {
            return;
        }
        let views = MatchRule::builder().msg_type(MessageType::Signal).sender(bus.to_string()).and_then(|b| b.interface(VIEW_IFACE));
        match subscribe(&self.conn, views.map(|b| b.build())).await {
            Ok(stream) => self.signals.borrow_mut().add(bus.to_string(), stream),
            Err(err) => tracing::warn!("calendar: cannot watch {bus}: {err}"),
        }
        if !bus.starts_with(EDS_NAMESPACE) {
            let owner = MatchRule::builder()
                .msg_type(MessageType::Signal)
                .sender("org.freedesktop.DBus")
                .and_then(|b| b.member("NameOwnerChanged"))
                .and_then(|b| b.arg(0, bus.to_string()));
            if let Ok(stream) = subscribe(&self.conn, owner.map(|b| b.build())).await {
                self.signals.borrow_mut().add(format!("owner:{bus}"), stream);
            }
        }
    }

    /// Drops the subscriptions of backend buses no calendar uses any more.
    fn prune(&self) {
        let used: HashSet<&str> = self.cals.iter().map(|c| c.bus.as_str()).collect();
        self.signals.borrow_mut().streams.retain(|(key, _)| {
            let bus = key.strip_prefix("owner:").unwrap_or(key);
            key == "sources" || key == "owners" || used.contains(bus)
        });
    }

    async fn source_list(&self) -> Option<Vec<(String, String)>> {
        let om = zbus::fdo::ObjectManagerProxy::builder(&self.conn)
            .destination(self.sources.as_str())
            .ok()?
            .path(SOURCES_PATH)
            .ok()?
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .ok()?;
        let objects = om.get_managed_objects().await.map_err(|err| tracing::warn!("calendar: cannot list sources: {err}")).ok()?;
        Some(
            objects
                .into_values()
                .filter_map(|ifaces| {
                    let props = ifaces.into_iter().find(|(name, _)| name.as_str() == SOURCE_IFACE)?.1;
                    let text = |k: &str| props.get(k).and_then(|v| String::try_from(v.try_clone().ok()?).ok());
                    Some((text("UID")?, text("Data")?))
                })
                .collect(),
        )
    }

    async fn reload_sources(&mut self) {
        let Some(list) = self.source_list().await else { return };
        self.registry_gone = false;
        let wanted = calendar_sources(&list);
        for cal in std::mem::take(&mut self.cals) {
            if wanted.contains(&cal.uid) {
                self.cals.push(cal);
            } else {
                self.dispose_view(&cal).await;
            }
        }
        for uid in wanted {
            if !self.cals.iter().any(|c| c.uid == uid)
                && let Some(cal) = self.open(&uid).await
            {
                self.cals.push(cal);
            }
        }
        self.prune();
    }

    async fn calendar(&self, cal: &Cal) -> zbus::Result<EdsCalendarProxy<'static>> {
        EdsCalendarProxy::builder(&self.conn)
            .destination(cal.bus.clone())?
            .path(cal.path.clone())?
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    async fn view(&self, cal: &Cal, path: &OwnedObjectPath) -> zbus::Result<CalendarViewProxy<'static>> {
        CalendarViewProxy::builder(&self.conn)
            .destination(cal.bus.clone())?
            .path(path.clone())?
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    async fn open(&self, uid: &str) -> Option<Cal> {
        let factory = CalendarFactoryProxy::builder(&self.conn)
            .destination(self.factory.as_str())
            .ok()?
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .ok()?;
        let (path, bus) = factory.open_calendar(uid).await.map_err(|err| tracing::warn!("calendar: cannot open {uid}: {err}")).ok()?;
        let mut cal = Cal {
            uid: uid.to_string(),
            bus,
            path: OwnedObjectPath::try_from(path).ok()?,
            view: None,
            objects: HashMap::new(),
            vtimezones: HashMap::new(),
            zones: HashMap::new(),
            missing: HashSet::new(),
        };
        self.watch_backend(&cal.bus).await;
        if let Ok(proxy) = self.calendar(&cal).await
            && let Err(err) = proxy.open().await
        {
            tracing::warn!("calendar: {uid} did not open: {err}");
        }
        self.query(&mut cal).await;
        Some(cal)
    }

    async fn dispose_view(&self, cal: &Cal) {
        if let Some(path) = &cal.view
            && let Ok(view) = self.view(cal, path).await
        {
            let _ = view.dispose().await;
        }
    }

    /// A fresh view for the current range, then the full list (the view only reports changes).
    async fn query(&self, cal: &mut Cal) {
        let sexp = self.sexp();
        self.dispose_view(cal).await;
        cal.view = None;
        let Ok(proxy) = self.calendar(cal).await else { return };
        match proxy.get_view(&sexp).await {
            Ok(path) => {
                if let Ok(view) = self.view(cal, &path).await {
                    // Flags 0 drops NOTIFY_INITIAL: GetObjectList below supplies the initial set.
                    let _ = view.set_flags(0).await;
                    if let Err(err) = view.start().await {
                        tracing::warn!("calendar: view for {} did not start: {err}", cal.uid);
                    }
                }
                cal.view = Some(path);
            }
            Err(err) => tracing::warn!("calendar: no view for {}: {err}", cal.uid),
        }
        match proxy.get_object_list(&sexp).await {
            Ok(objects) => {
                cal.objects.clear();
                objects.iter().for_each(|o| cal.add(o));
            }
            Err(err) => tracing::warn!("calendar: cannot list {}: {err}", cal.uid),
        }
        self.resolve_zones(cal).await;
    }

    /// IANA names first, then the component's own VTIMEZONE, then the backend's GetTimezone.
    async fn resolve_zones(&self, cal: &mut Cal) {
        let wanted: HashSet<String> = cal.objects.values().flat_map(|e| e.tzids()).map(str::to_string).collect();
        for id in wanted {
            if cal.zones.contains_key(&id) || cal.missing.contains(&id) {
                continue;
            }
            let mut zone = Zone::named(&id).or_else(|| cal.vtimezones.get(&id).and_then(|c| Zone::from_vtimezone(c, VTIMEZONE_HORIZON)));
            if zone.is_none()
                && let Ok(proxy) = self.calendar(cal).await
                && let Ok(text) = proxy.get_timezone(&id).await
            {
                zone = ical::parse_calendar(&text).1.first().and_then(|(_, c)| Zone::from_vtimezone(c, VTIMEZONE_HORIZON));
            }
            match zone {
                Some(z) => {
                    cal.zones.insert(id, z);
                }
                None => {
                    tracing::debug!("calendar: unknown time zone {id}; treated as local");
                    cal.missing.insert(id);
                }
            }
        }
    }

    async fn request(&mut self, request: CalRequest) {
        let CalRequest::Range { today, month } = request;
        let local = Zone::local();
        if (today, month) == self.range && local == self.local {
            return;
        }
        self.range = (today, month);
        self.local = local;
        let mut cals = std::mem::take(&mut self.cals);
        for cal in &mut cals {
            self.query(cal).await;
        }
        self.cals = cals;
    }

    async fn message(&mut self, msg: &Message) {
        let header = msg.header();
        let (Some(member), Some(iface)) = (header.member(), header.interface()) else { return };
        let path = header.path().map(|p| p.as_str().to_string()).unwrap_or_default();
        match (iface.as_str(), member.as_str()) {
            (VIEW_IFACE, kind @ ("ObjectsAdded" | "ObjectsModified" | "ObjectsRemoved")) => {
                let Ok(items) = msg.body().deserialize::<Vec<String>>() else { return };
                let mut cals = std::mem::take(&mut self.cals);
                if let Some(cal) = cals.iter_mut().find(|c| c.view.as_ref().is_some_and(|v| v.as_str() == path)) {
                    for item in &items {
                        if kind == "ObjectsRemoved" { cal.remove(item) } else { cal.add(item) }
                    }
                    if kind != "ObjectsRemoved" {
                        self.resolve_zones(cal).await;
                    }
                }
                self.cals = cals;
            }
            ("org.freedesktop.DBus", "NameOwnerChanged") => {
                let Ok((name, _, owner)) = msg.body().deserialize::<(String, String, String)>() else { return };
                match (name == self.sources, owner.is_empty()) {
                    (true, true) => {
                        tracing::info!("calendar: the evolution-data-server source registry left the bus");
                        self.cals.clear();
                        self.prune();
                        self.registry_gone = true;
                        self.last = None;
                        send(&self.events, ProviderState::Absent);
                    }
                    (true, false) => self.sources_dirty = true,
                    (false, true) if self.cals.iter().any(|c| c.bus == name) => {
                        // A backend subprocess exited: drop its calendars so the reload reopens them.
                        self.cals.retain(|c| c.bus != name);
                        self.sources_dirty = true;
                    }
                    _ => {}
                }
            }
            _ if path.starts_with(SOURCES_PATH) => self.sources_dirty = true,
            _ => {}
        }
    }

    fn emit(&mut self) {
        if self.registry_gone {
            return;
        }
        let windows = super::windows(self.range.0, self.range.1);
        let mut all: Vec<Instance> = self
            .cals
            .iter()
            .flat_map(|c| {
                let events: Vec<Event> = c.objects.values().cloned().collect();
                instances(&c.uid, &events, &c.zones, &self.local, &windows)
            })
            .collect();
        all.sort_by(|a, b| (a.start, &a.title, &a.key).cmp(&(b.start, &b.title, &b.key)));
        if self.last.as_ref() != Some(&all) {
            send(&self.events, ProviderState::Live(Items { instances: all.clone(), tasks: Vec::new() }));
            self.last = Some(all);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_newest_service_version() {
        let names: Vec<String> = [
            "org.gnome.evolution.dataserver.Sources4",
            "org.gnome.evolution.dataserver.Sources5",
            "org.gnome.evolution.dataserver.Calendar8",
            "org.gnome.evolution.dataserver.Calendar8.Subprocess.Backend",
            "org.gnome.evolution.dataserver.CalendarX",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(pick_service(&names, SOURCES_PREFIX).as_deref(), Some("org.gnome.evolution.dataserver.Sources5"));
        assert_eq!(pick_service(&names, CALENDAR_PREFIX).as_deref(), Some("org.gnome.evolution.dataserver.Calendar8"));
        assert_eq!(pick_service(&names[..1], CALENDAR_PREFIX), None);
    }

    #[test]
    fn enabled_calendar_sources() {
        let s = |uid: &str, data: &str| (uid.to_string(), data.to_string());
        let sources = [
            s("personal", "[Data Source]\nDisplayName=Personal\nEnabled=true\nParent=local-stub\n\n[Calendar]\nBackendName=local\nSelected=true\n"),
            s("local-stub", "[Data Source]\nDisplayName=On This Computer\nEnabled=true\n"),
            s("hidden", "[Data Source]\nEnabled=true\n[Calendar]\nSelected=false\n"),
            s("off", "[Data Source]\nEnabled=false\n[Calendar]\nBackendName=caldav\n"),
            s("google", "[Data Source]\nEnabled=true\n[Collection]\nCalendarEnabled=false\n"),
            s("google-cal", "[Data Source]\nEnabled=true\nParent=google\n[Calendar]\nBackendName=caldav\n"),
            s("work", "[Data Source]\nEnabled=true\n[Collection]\nCalendarEnabled=true\n"),
            s("work-cal", "[Data Source]\nEnabled=true\nParent=work\n[Calendar]\n"),
            s("orphan", "[Data Source]\nEnabled=true\nParent=gone\n[Calendar]\n"),
            s("contacts", "[Data Source]\nEnabled=true\n[Address Book]\nBackendName=local\n"),
        ];
        assert_eq!(calendar_sources(&sources), vec!["orphan", "personal", "work-cal"]);
    }

    #[test]
    fn removed_ids() {
        assert_eq!(removed_id("abc"), ("abc".into(), String::new()));
        assert_eq!(removed_id("abc\n20261127T150000Z"), ("abc".into(), "20261127T150000Z".into()));
    }

    #[test]
    fn range_sexps() {
        let at = |d: Date, h: i64, m: i64| ical::wall(d, h * 3600 + m * 60);
        let one = range_sexp(&[(at((2026, 11, 1), 0, 0), at((2026, 12, 8), 12, 30))]);
        assert_eq!(one, r#"(occur-in-time-range? (make-time "20261101T000000Z") (make-time "20261208T123000Z"))"#);
        assert!(range_sexp(&[(0, DAY), (DAY, 2 * DAY)]).starts_with("(or (occur-in-time-range? "));
    }

    #[test]
    fn ical_text_to_instances() {
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:r\r\nDTSTART;TZID=Europe/Berlin:20261127T130000\r\n\
            DTEND;TZID=Europe/Berlin:20261127T134500\r\nSUMMARY:Design\r\n  review\r\nLOCATION:https://us02web.zoom.us/j/1\r\n\
            END:VEVENT\r\nEND:VCALENDAR\r\n";
        let (events, _) = ical::parse_calendar(text);
        let zones: HashMap<String, Zone> =
            [("Europe/Berlin".to_string(), Zone::from_posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap())].into_iter().collect();
        let local = Zone::fixed(3 * 3600);
        let got = instances("personal", &events, &zones, &local, &super::super::windows((2026, 11, 27), (2026, 11)));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].key, ItemKey { provider: ProviderId::Eds, source: "personal".into(), uid: "r".into() });
        assert_eq!((ical::hm(got[0].start), ical::hm(got[0].end)), ("15:00".into(), "15:45".into()));
        assert_eq!(got[0].title, "Design review");
        assert_eq!(got[0].link.as_deref(), Some("https://us02web.zoom.us/j/1"));
        assert!(instances("personal", &events, &zones, &local, &super::super::windows((2027, 1, 10), (2027, 1))).is_empty());
    }

    #[test]
    fn view_changes_update_the_store() {
        let mut cal = Cal {
            uid: "c".into(),
            bus: "b".into(),
            path: OwnedObjectPath::try_from("/x").unwrap(),
            view: None,
            objects: HashMap::new(),
            vtimezones: HashMap::new(),
            zones: HashMap::new(),
            missing: HashSet::new(),
        };
        cal.add("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261127T150000Z\r\nSUMMARY:One\r\nEND:VEVENT\r\n");
        cal.add("BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20261128T150000Z\r\nDTSTART:20261128T160000Z\r\nEND:VEVENT\r\n");
        cal.add("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261127T150000Z\r\nSUMMARY:Renamed\r\nEND:VEVENT\r\n");
        assert_eq!(cal.objects.len(), 2);
        assert_eq!(cal.objects[&("a".into(), String::new())].summary, "Renamed");
        cal.remove("a\n20261128T150000Z");
        assert_eq!(cal.objects.len(), 1);
        cal.remove("a");
        assert!(cal.objects.is_empty());
    }
}
