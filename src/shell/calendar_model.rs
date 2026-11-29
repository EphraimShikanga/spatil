//! Provider-neutral calendar model: every provider's events and tasks, merged into grid dots and the upcoming list.

#[path = "eds.rs"]
pub mod eds;
#[path = "ical.rs"]
pub mod ical;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::Poll;

use calloop::channel::Sender;
use futures_util::future::poll_fn;
use futures_util::task::AtomicWaker;

pub use ical::{DAY, Date};

const UPCOMING_DAYS: i64 = 7;
const MAX_UPCOMING: usize = 3;
const DAY_LABELS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MEETING_HOSTS: [&str; 3] = ["meet.google.com", "zoom.us", "teams.microsoft.com"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProviderId {
    Eds,
}

impl ProviderId {
    pub fn name(self) -> &'static str {
        match self {
            ProviderId::Eds => "evolution-data-server",
        }
    }
}

/// Where an item lives: the provider, its calendar or list within it, and the item's UID.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemKey {
    pub provider: ProviderId,
    pub source: String,
    pub uid: String,
}

/// One event instance in local wall seconds (see `ical`).
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub key: ItemKey,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    pub location: Option<String>,
    pub link: Option<String>,
}

/// A to-do item; no provider fills these yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub key: ItemKey,
    pub title: String,
    /// Local wall seconds; midnight of the day when `due_all_day`.
    pub due: Option<i64>,
    pub due_all_day: bool,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Items {
    pub instances: Vec<Instance>,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProviderState {
    /// The service, account or daemon is not there.
    Absent,
    /// Everything in the requested windows.
    Live(Items),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderUpdate {
    pub provider: ProviderId,
    pub state: ProviderState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalRequest {
    /// Today and the month on show; every provider re-queries `windows()` when either changes.
    Range { today: Date, month: (i32, u32) },
}

/// A row of the upcoming list, shaped like `demo::CalendarEvent`, plus the link Join opens.
#[derive(Debug, Clone, PartialEq)]
pub struct Upcoming {
    pub key: ItemKey,
    pub date: Date,
    pub start: String,
    pub end: Option<String>,
    pub day_label: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub join: bool,
    pub link: Option<String>,
}

// ---- Providers ----

/// A provider's worker: it sends `ProviderUpdate`s for its own id and takes `CalRequest`s.
pub type Spawn = fn(Sender<ProviderUpdate>) -> Option<mpsc::Sender<CalRequest>>;

pub const PROVIDERS: &[(ProviderId, Spawn)] = &[(ProviderId::Eds, eds::spawn)];

/// The request side of every running provider.
#[derive(Debug, Default)]
pub struct Providers {
    requests: Vec<mpsc::Sender<CalRequest>>,
}

impl Providers {
    pub fn request(&self, request: CalRequest) {
        for tx in &self.requests {
            let _ = tx.send(request);
        }
    }
}

/// Starts every provider; one that cannot start is reported Absent at once.
pub fn spawn_all(events: Sender<ProviderUpdate>) -> (Providers, Calendars) {
    let mut requests = Vec::new();
    for (id, spawn) in PROVIDERS {
        match spawn(events.clone()) {
            Some(tx) => requests.push(tx),
            None => {
                let _ = events.send(ProviderUpdate { provider: *id, state: ProviderState::Absent });
            }
        }
    }
    let ids: Vec<ProviderId> = PROVIDERS.iter().map(|(id, _)| *id).collect();
    (Providers { requests }, Calendars::new(&ids))
}

/// Requests for an async worker: a bridge thread drains the std channel and wakes `next()`.
#[derive(Default)]
pub struct RequestInbox {
    queue: Mutex<VecDeque<CalRequest>>,
    waker: AtomicWaker,
    closed: AtomicBool,
}

impl RequestInbox {
    /// The sender providers return from `spawn`, and the inbox their worker awaits.
    pub fn bridge(thread: &str) -> Option<(mpsc::Sender<CalRequest>, Arc<RequestInbox>)> {
        let (requests, incoming) = mpsc::channel::<CalRequest>();
        let inbox = Arc::new(RequestInbox::default());
        let bridge = inbox.clone();
        std::thread::Builder::new()
            .name(thread.into())
            .spawn(move || {
                while let Ok(r) = incoming.recv() {
                    bridge.push(Some(r));
                }
                bridge.push(None);
            })
            .map_err(|err| tracing::warn!("could not start {thread}: {err}"))
            .ok()?;
        Some((requests, inbox))
    }

    fn push(&self, request: Option<CalRequest>) {
        match request {
            Some(r) => {
                if let Ok(mut q) = self.queue.lock() {
                    q.push_back(r);
                }
            }
            None => self.closed.store(true, Ordering::SeqCst),
        }
        self.waker.wake();
    }

    /// The latest queued request; older ones are superseded. None once the sender is gone.
    pub async fn next(&self) -> Option<CalRequest> {
        poll_fn(|cx| {
            self.waker.register(cx.waker());
            let latest = self.queue.lock().ok().and_then(|mut q| {
                let last = q.pop_back();
                q.clear();
                last
            });
            match latest {
                Some(r) => Poll::Ready(Some(r)),
                None if self.closed.load(Ordering::SeqCst) => Poll::Ready(None),
                None => Poll::Pending,
            }
        })
        .await
    }
}

// ---- The merged view the panel reads ----

/// What the compositor holds: the merged model, the providers' request side, and the last Range sent.
#[derive(Debug, Default)]
pub struct CalendarLive {
    pub model: Calendars,
    pub providers: Providers,
    sent: Option<CalRequest>,
}

impl CalendarLive {
    pub fn new(model: Calendars, providers: Providers) -> CalendarLive {
        CalendarLive { model, providers, sent: None }
    }

    /// Sends `Range` when today or the month on show differs from the last one sent.
    pub fn sync(&mut self, today: Date, month: (i32, u32)) {
        let request = CalRequest::Range { today, month };
        if self.sent != Some(request) {
            self.providers.request(request);
            self.sent = Some(request);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Calendars {
    /// None until a provider first reports.
    states: BTreeMap<ProviderId, Option<ProviderState>>,
    items: Items,
    days: HashSet<Date>,
}

impl Calendars {
    pub fn new(providers: &[ProviderId]) -> Calendars {
        Calendars { states: providers.iter().map(|p| (*p, None)).collect(), ..Calendars::default() }
    }

    pub fn apply(&mut self, update: ProviderUpdate) {
        self.states.insert(update.provider, Some(update.state));
        self.items = merge(self.states.values().flatten());
        self.days = event_days(&self.items.instances);
    }

    /// Every provider has reported Absent (or there are none).
    pub fn is_absent(&self) -> bool {
        self.states.values().all(|s| matches!(s, Some(ProviderState::Absent)))
    }

    pub fn is_live(&self) -> bool {
        self.states.values().any(|s| matches!(s, Some(ProviderState::Live(_))))
    }

    pub fn instances(&self) -> &[Instance] {
        &self.items.instances
    }

    pub fn tasks(&self) -> &[Task] {
        &self.items.tasks
    }

    pub fn has_events_on(&self, date: Date) -> bool {
        self.days.contains(&date)
    }

    pub fn upcoming(&self, now: i64) -> Vec<Upcoming> {
        upcoming(&self.items.instances, now)
    }
}

/// Live providers' items in one list, sorted by start. The same UID at the same start is one
/// event reached twice (an invite in two calendars, or one account through two providers).
pub fn merge<'a>(states: impl IntoIterator<Item = &'a ProviderState>) -> Items {
    let mut items = Items::default();
    for state in states {
        if let ProviderState::Live(live) = state {
            items.instances.extend(live.instances.iter().cloned());
            items.tasks.extend(live.tasks.iter().cloned());
        }
    }
    items.instances.sort_by(|a, b| (a.start, &a.title, &a.key).cmp(&(b.start, &b.title, &b.key)));
    let mut seen = HashSet::new();
    items.instances.retain(|i| seen.insert((i.key.uid.clone(), i.start)));
    items.tasks.sort_by(|a, b| (a.done, a.due.is_none(), a.due, &a.title).cmp(&(b.done, b.due.is_none(), b.due, &b.title)));
    items
}

// ---- Pure model ----

pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Local wall seconds now, from the same libc clock as the card's foot.
pub fn local_now() -> i64 {
    // SAFETY: time accepts a null pointer; localtime_r writes only into `tm`, which outlives the call.
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return now as i64;
    }
    now as i64 + tm.tm_gmtoff as i64
}

/// The local windows every provider fills: the month's grid through 7 days after the month,
/// and today plus 7 days.
pub fn windows(today: Date, (y, m): (i32, u32)) -> [(i64, i64); 2] {
    let first = ical::days_from_civil((y, m, 1));
    let grid = first - ical::weekday(first) as i64;
    let after = first + ical::days_in_month(y, m) as i64;
    let t = ical::days_from_civil(today);
    [(grid * DAY, (after + 7) * DAY), (t * DAY, (t + UPCOMING_DAYS) * DAY)]
}

/// The dates that get a dot: every day an instance touches.
pub fn event_days(instances: &[Instance]) -> HashSet<Date> {
    let mut out = HashSet::new();
    for i in instances {
        let first = i.start.div_euclid(DAY);
        let last = (i.end.max(i.start + 1) - 1).div_euclid(DAY).min(first + 366);
        out.extend((first..=last).map(ical::civil_from_days));
    }
    out
}

fn relative(start: i64, now: i64) -> String {
    if start <= now {
        return "Now".into();
    }
    let min = (start - now + 59) / 60;
    match (min / 60, min % 60) {
        (0, m) => format!("In {m} min"),
        (h, 0) => format!("In {h} h"),
        (h, m) => format!("In {h} h {m:02} min"),
    }
}

fn describe(i: &Instance, first: bool, now: i64) -> Upcoming {
    let today = now.div_euclid(DAY);
    let is_today = i.start.div_euclid(DAY) <= today;
    let (start, end, day_label) = match (is_today, i.all_day) {
        (true, true) => (String::new(), None, Some("All day".to_string())),
        (true, false) => (ical::hm(i.start), (i.end > i.start).then(|| ical::hm(i.end)), None),
        (false, all_day) => (
            if all_day { String::new() } else { ical::hm(i.start) },
            None,
            Some(DAY_LABELS[ical::weekday(i.start.div_euclid(DAY)) as usize].to_string()),
        ),
    };
    let kind = if i.link.is_some() { Some("video call".to_string()) } else { i.location.clone() };
    let detail = match (first, is_today && !i.all_day, kind) {
        (false, _, _) => None,
        (true, true, Some(kind)) => Some(format!("{} · {kind}", relative(i.start, now))),
        (true, true, None) => Some(relative(i.start, now)),
        (true, false, kind) => kind,
    };
    Upcoming {
        key: i.key.clone(),
        date: ical::civil_from_days(if is_today { today } else { i.start.div_euclid(DAY) }),
        start,
        end,
        day_label,
        title: if i.title.is_empty() { "Untitled event".into() } else { i.title.clone() },
        detail,
        join: i.link.is_some(),
        link: i.link.clone(),
    }
}

/// Today's remaining timed events, then today's all-day ones, then the next six days'; at most 3.
pub fn upcoming(instances: &[Instance], now: i64) -> Vec<Upcoming> {
    let today = now.div_euclid(DAY);
    let (day_end, horizon) = ((today + 1) * DAY, (today + UPCOMING_DAYS) * DAY);
    let on_today = |i: &&Instance| i.start < day_end && i.end.max(i.start + 1) > now;
    let mut timed: Vec<&Instance> = instances.iter().filter(on_today).filter(|i| !i.all_day).collect();
    timed.sort_by_key(|i| i.start);
    let all_day = instances.iter().filter(on_today).filter(|i| i.all_day);
    let mut later: Vec<&Instance> = instances.iter().filter(|i| i.start >= day_end && i.start < horizon).collect();
    later.sort_by_key(|i| (i.start, !i.all_day));
    timed
        .into_iter()
        .chain(all_day)
        .chain(later)
        .take(MAX_UPCOMING)
        .enumerate()
        .map(|(n, i)| describe(i, n == 0, now))
        .collect()
}

// ---- Meeting links ----

fn links(text: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lower.len() {
        let rest = &lower[i..];
        let scheme = ["https://", "http://"].into_iter().find(|s| rest.starts_with(s));
        let bare = scheme.is_none()
            && MEETING_HOSTS.iter().any(|h| rest.starts_with(h) && rest[h.len()..].starts_with('/'))
            && !lower[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '.' || c == '/' || c == '-');
        if scheme.is_none() && !bare {
            i += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || "<>\"'()[]{}|\\^`".contains(c)).map_or(lower.len(), |e| i + e);
        let link = text[i..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if link.len() > scheme.map_or(0, str::len) {
            out.push(if bare { format!("https://{link}") } else { link.to_string() });
        }
        i = end.max(i + 1);
    }
    out
}

fn host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    Some(host.to_ascii_lowercase())
}

pub fn is_meeting(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && host(&lower).is_some_and(|h| MEETING_HOSTS.iter().any(|m| h == *m || h.ends_with(&format!(".{m}"))))
}

/// The link Join opens: any https URL in `url`, else a meet.google.com, zoom.us or
/// teams.microsoft.com link in `location` or `description`.
pub fn meeting_link(url: Option<&str>, location: Option<&str>, description: Option<&str>) -> Option<String> {
    if let Some(link) = url.into_iter().flat_map(links).find(|l| is_meeting(l) || l.to_ascii_lowercase().starts_with("https://")) {
        return Some(link);
    }
    [location, description].into_iter().flatten().flat_map(links).find(|l| is_meeting(l))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(date: Date, h: i64, m: i64) -> i64 {
        ical::wall(date, h * 3600 + m * 60)
    }

    fn key(uid: &str) -> ItemKey {
        ItemKey { provider: ProviderId::Eds, source: "personal".into(), uid: uid.into() }
    }

    fn timed(title: &str, start: i64, end: i64) -> Instance {
        Instance { key: key(title), start, end, all_day: false, title: title.into(), location: None, link: None }
    }

    fn all_day(title: &str, date: Date, days: i64) -> Instance {
        let start = ical::wall(date, 0);
        Instance { key: key(title), start, end: start + days * DAY, all_day: true, title: title.into(), location: None, link: None }
    }

    fn live(instances: Vec<Instance>) -> ProviderState {
        ProviderState::Live(Items { instances, tasks: Vec::new() })
    }

    #[test]
    fn query_windows() {
        let [grid, next] = windows((2026, 11, 27), (2026, 11));
        assert_eq!(ical::date_of(grid.0), (2026, 10, 26), "the Monday before November 1st");
        assert_eq!(ical::date_of(grid.1), (2026, 12, 8), "7 days past the month");
        assert_eq!((ical::date_of(next.0), ical::date_of(next.1)), ((2026, 11, 27), (2026, 12, 4)));
    }

    #[test]
    fn dots_cover_every_day_touched() {
        let events = [
            all_day("Trip", (2026, 11, 28), 3),
            timed("Late", at((2026, 11, 3), 23, 0), at((2026, 11, 4), 1, 0)),
            timed("Point", at((2026, 11, 10), 9, 0), at((2026, 11, 10), 9, 0)),
            timed("To midnight", at((2026, 11, 12), 22, 0), at((2026, 11, 13), 0, 0)),
        ];
        let mut days: Vec<Date> = event_days(&events).into_iter().collect();
        days.sort();
        assert_eq!(days, vec![(2026, 11, 3), (2026, 11, 4), (2026, 11, 10), (2026, 11, 12), (2026, 11, 28), (2026, 11, 29), (2026, 11, 30)]);
    }

    #[test]
    fn upcoming_matches_the_design() {
        let mut review = timed("Design review", at((2026, 11, 27), 15, 0), at((2026, 11, 27), 15, 45));
        review.link = Some("https://meet.google.com/abc-defg-hij".into());
        let events = [
            timed("Breakfast", at((2026, 11, 27), 8, 0), at((2026, 11, 27), 9, 0)),
            all_day("Spatil 0.3 release", (2026, 11, 28), 1),
            timed("Gym", at((2026, 11, 27), 18, 30), at((2026, 11, 27), 19, 0)),
            review,
            timed("Dentist", at((2026, 11, 30), 10, 0), at((2026, 11, 30), 11, 0)),
        ];
        let list = upcoming(&events, at((2026, 11, 27), 14, 32));
        assert_eq!(list.len(), 3);
        assert_eq!(
            list[0],
            Upcoming {
                key: key("Design review"),
                date: (2026, 11, 27),
                start: "15:00".into(),
                end: Some("15:45".into()),
                day_label: None,
                title: "Design review".into(),
                detail: Some("In 28 min · video call".into()),
                join: true,
                link: Some("https://meet.google.com/abc-defg-hij".into()),
            }
        );
        assert_eq!((list[1].title.as_str(), list[1].start.as_str(), list[1].end.as_deref(), list[1].detail.as_deref()), ("Gym", "18:30", Some("19:00"), None));
        assert_eq!((list[2].title.as_str(), list[2].day_label.as_deref(), list[2].date), ("Spatil 0.3 release", Some("Sat"), (2026, 11, 28)));
        assert!(!list[2].join);
    }

    #[test]
    fn upcoming_ordering_and_limits() {
        let events = [
            all_day("Holiday", (2026, 11, 27), 1),
            timed("Ongoing", at((2026, 11, 27), 14, 0), at((2026, 11, 27), 15, 0)),
            timed("Far", at((2026, 12, 4), 9, 0), at((2026, 12, 4), 10, 0)),
            timed("Past", at((2026, 11, 27), 9, 0), at((2026, 11, 27), 10, 0)),
        ];
        let now = at((2026, 11, 27), 14, 32);
        let list = upcoming(&events, now);
        let titles: Vec<&str> = list.iter().map(|u| u.title.as_str()).collect();
        assert_eq!(titles, vec!["Ongoing", "Holiday"], "a week out is past the list; finished events drop");
        assert_eq!(list[0].detail.as_deref(), Some("Now"));
        assert_eq!((list[1].day_label.as_deref(), list[1].start.as_str()), (Some("All day"), ""));
        assert!(upcoming(&[], now).is_empty(), "the empty state");
    }

    #[test]
    fn first_row_details() {
        let now = at((2026, 11, 27), 9, 0);
        let mut ev = timed("Planning", at((2026, 11, 27), 11, 5), at((2026, 11, 27), 12, 0));
        ev.location = Some("Room 4".into());
        assert_eq!(upcoming(std::slice::from_ref(&ev), now)[0].detail.as_deref(), Some("In 2 h 05 min · Room 4"));
        ev.start = at((2026, 11, 27), 12, 0);
        assert_eq!(upcoming(std::slice::from_ref(&ev), now)[0].detail.as_deref(), Some("In 3 h · Room 4"));
        ev.start = at((2026, 11, 27), 9, 0) + 30;
        assert_eq!(upcoming(std::slice::from_ref(&ev), now)[0].detail.as_deref(), Some("In 1 min · Room 4"));
        let mut tomorrow = timed("", at((2026, 11, 28), 9, 0), at((2026, 11, 28), 10, 0));
        tomorrow.location = Some("Café".into());
        let row = &upcoming(std::slice::from_ref(&tomorrow), now)[0];
        assert_eq!((row.title.as_str(), row.day_label.as_deref(), row.detail.as_deref()), ("Untitled event", Some("Sat"), Some("Café")));
    }

    #[test]
    fn aggregate_is_absent_only_when_every_provider_is() {
        let mut cals = Calendars::new(&[ProviderId::Eds]);
        assert!(!cals.is_absent() && !cals.is_live(), "pending until the first report");
        cals.apply(ProviderUpdate { provider: ProviderId::Eds, state: ProviderState::Absent });
        assert!(cals.is_absent());
        assert!(Calendars::new(&[]).is_absent(), "no providers at all");
        let gym = timed("Gym", at((2026, 11, 27), 18, 30), at((2026, 11, 27), 19, 0));
        cals.apply(ProviderUpdate { provider: ProviderId::Eds, state: live(vec![gym]) });
        assert!(cals.is_live() && !cals.is_absent());
        assert!(cals.has_events_on((2026, 11, 27)));
        assert_eq!(cals.upcoming(at((2026, 11, 27), 9, 0)).len(), 1);
        cals.apply(ProviderUpdate { provider: ProviderId::Eds, state: live(Vec::new()) });
        assert!(!cals.has_events_on((2026, 11, 27)), "a new report replaces the provider's items");
    }

    #[test]
    fn merge_sorts_and_drops_duplicate_uids() {
        let a = timed("B", at((2026, 11, 27), 10, 0), at((2026, 11, 27), 11, 0));
        let mut twin = a.clone();
        twin.key.source = "work".into();
        let b = timed("A", at((2026, 11, 27), 9, 0), at((2026, 11, 27), 9, 30));
        let mut task = Task { key: key("t1"), title: "Pay rent".into(), due: Some(at((2026, 11, 30), 0, 0)), due_all_day: true, done: false };
        let done = Task { done: true, ..task.clone() };
        task.key.uid = "t2".into();
        let state = ProviderState::Live(Items { instances: vec![a, twin, b], tasks: vec![done, task] });
        let items = merge([&state, &ProviderState::Absent]);
        let titles: Vec<&str> = items.instances.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, vec!["A", "B"]);
        assert_eq!(items.instances[1].key.source, "personal");
        assert_eq!((items.tasks[0].done, items.tasks[1].done), (false, true), "open tasks first");
    }

    #[test]
    fn meeting_links() {
        let meet = "https://meet.google.com/abc-defg-hij";
        assert_eq!(meeting_link(None, None, Some(&format!("Join: {meet}\nOr dial in"))).as_deref(), Some(meet));
        assert_eq!(
            meeting_link(None, Some("https://us02web.zoom.us/j/123?pwd=x."), None).as_deref(),
            Some("https://us02web.zoom.us/j/123?pwd=x")
        );
        assert!(meeting_link(None, None, Some("<a href=\"https://teams.microsoft.com/l/meetup-join/1\">Join</a>")).is_some());
        assert_eq!(meeting_link(None, Some("meet.google.com/abc-defg-hij"), None).as_deref(), Some(meet));
        assert_eq!(meeting_link(Some("https://example.org/event"), None, None).as_deref(), Some("https://example.org/event"));
        assert_eq!(meeting_link(Some("http://example.org/event"), None, None), None, "a plain http URL is not a call");
        assert_eq!(meeting_link(None, Some("https://example.org/room"), Some("Bring snacks")), None);
        assert_eq!(meeting_link(None, None, Some("https://notzoom.us/j/1 and https://zoom.us.evil.com/j")), None);
        assert_eq!(meeting_link(None, Some("Room 4"), None), None);
        assert!(is_meeting("HTTPS://Meet.Google.com/x"));
    }
}
