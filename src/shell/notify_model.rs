//! The live notification model behind Alerts, Arrival and the rim dot.

use std::collections::HashSet;

pub const BANNER_MS: f32 = 4000.0;
pub const CRITICAL_BANNER_MS: f32 = 10_000.0;
pub const EARLIER_MAX: usize = 20;
pub const MAX_BUTTONS: usize = 3;
pub const DEFAULT_ACTION: &str = "default";
/// The design's chip icon when neither the app nor its desktop entry names one.
pub const FALLBACK_ICON: &str = "alert-message";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

impl Urgency {
    pub fn from_byte(byte: u8) -> Self {
        match byte {
            0 => Self::Low,
            2 => Self::Critical,
            _ => Self::Normal,
        }
    }

    pub fn banner_ms(self) -> f32 {
        if self == Self::Critical { CRITICAL_BANNER_MS } else { BANNER_MS }
    }
}

/// A moment: unix milliseconds plus the local calendar fields it fell on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub unix_ms: u64,
    pub date: (i32, u32, u32),
    pub hour: u32,
    pub minute: u32,
}

impl Stamp {
    pub fn now() -> Self {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        Self::at(ms)
    }

    pub fn at(unix_ms: u64) -> Self {
        let secs = (unix_ms / 1000) as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: localtime_r writes only into `tm`, which outlives the call.
        if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
            return Self { unix_ms, date: (1970, 1, 1), hour: 0, minute: 0 };
        }
        Self {
            unix_ms,
            date: (tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32),
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
        }
    }
}

/// "now" under a minute, "N min" under an hour, then the local "HH:MM" it arrived.
pub fn relative_time(arrived: &Stamp, now: &Stamp) -> String {
    let secs = now.unix_ms.saturating_sub(arrived.unix_ms) / 1000;
    match secs {
        0..60 => "now".to_string(),
        60..3600 => format!("{} min", secs / 60),
        _ => format!("{:02}:{:02}", arrived.hour, arrived.minute),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

/// Notifications 1.2 body markup: `<b>` and `<i>` become runs, every other tag goes, entities decode.
pub fn parse_markup(markup: &str) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let (mut bold, mut italic) = (0u32, 0u32);
    let mut text = String::new();
    let flush = |spans: &mut Vec<Span>, text: &mut String, bold: u32, italic: u32| {
        if text.is_empty() {
            return;
        }
        let (b, i) = (bold > 0, italic > 0);
        match spans.last_mut() {
            Some(last) if last.bold == b && last.italic == i => last.text.push_str(text),
            _ => spans.push(Span { text: text.clone(), bold: b, italic: i }),
        }
        text.clear();
    };
    let mut rest = markup;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && let Some((tag, after)) = split_tag(rest)
        {
            let closing = tag.starts_with('/');
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();
            if (name == "b" || name == "i") && !tag.ends_with('/') {
                flush(&mut spans, &mut text, bold, italic);
                let counter = if name == "b" { &mut bold } else { &mut italic };
                *counter = if closing { counter.saturating_sub(1) } else { *counter + 1 };
            }
            rest = after;
            continue;
        }
        if c == '&'
            && let Some((decoded, after)) = split_entity(rest)
        {
            text.push(decoded);
            rest = after;
            continue;
        }
        text.push(c);
        rest = &rest[c.len_utf8()..];
    }
    flush(&mut spans, &mut text, bold, italic);
    spans
}

/// A `<…>` that reads as a tag; a lone `<` (as in "a < b") stays text.
fn split_tag(s: &str) -> Option<(&str, &str)> {
    let inner = &s[1..];
    let first = inner.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '/' || first == '!') {
        return None;
    }
    let end = inner.find('>')?;
    Some((inner[..end].trim(), &inner[end + 1..]))
}

fn split_entity(s: &str) -> Option<(char, &str)> {
    let end = s.bytes().take(12).position(|b| b == b';')?;
    let name = &s[1..end];
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => {
            let code = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                name.strip_prefix('#')?.parse().ok()?
            };
            char::from_u32(code)?
        }
    };
    Some((c, &s[end + 1..]))
}

pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub key: String,
    pub label: String,
}

/// Pairs the flat `[key, label, …]` list; a trailing key without a label is dropped.
pub fn pair_actions(flat: &[String]) -> Vec<(String, String)> {
    flat.as_chunks::<2>().0.iter().map(|[k, l]| (k.clone(), l.clone())).collect()
}

/// The drawn buttons (first is primary, at most 3, never "default") and whether a body click fires "default".
pub fn layout_actions(actions: &[(String, String)]) -> (Vec<Button>, bool) {
    let has_default = actions.iter().any(|(k, _)| k == DEFAULT_ACTION);
    let buttons = actions
        .iter()
        .filter(|(k, _)| k != DEFAULT_ACTION)
        .map(|(k, l)| Button { key: k.clone(), label: if l.is_empty() { k.clone() } else { l.clone() } })
        .take(MAX_BUTTONS)
        .collect();
    (buttons, has_default)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub id: u32,
    pub app: String,
    /// What stacks group on: the desktop entry, else the lowercased app name.
    pub app_key: String,
    /// A theme icon name or an absolute path; `None` draws [`FALLBACK_ICON`].
    pub icon: Option<String>,
    pub summary: String,
    pub body: Vec<Span>,
    pub actions: Vec<(String, String)>,
    pub urgency: Urgency,
    pub resident: bool,
    pub transient: bool,
    /// Milliseconds; -1 is the server default, 0 never.
    pub expire_timeout: i32,
    pub arrived: Stamp,
    pub seen: bool,
}

impl Notification {
    pub fn new(id: u32, app: &str, summary: &str, arrived: Stamp) -> Self {
        Self {
            id,
            app: app.to_string(),
            app_key: app.to_lowercase(),
            icon: None,
            summary: summary.to_string(),
            body: Vec::new(),
            actions: Vec::new(),
            urgency: Urgency::Normal,
            resident: false,
            transient: false,
            expire_timeout: -1,
            arrived,
            seen: false,
        }
    }

    /// When a transient notification leaves the lists; never before its banner would fold.
    pub fn deadline_ms(&self) -> Option<u64> {
        if !self.transient || self.expire_timeout == 0 {
            return None;
        }
        let banner = self.urgency.banner_ms() as u64;
        let timeout = if self.expire_timeout < 0 { banner } else { (self.expire_timeout as u64).max(banner) };
        Some(self.arrived.unix_ms + timeout)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Arrival {
    /// Show the Arrival banner for `hold_ms`.
    Banner { id: u32, hold_ms: f32 },
    /// Collected without a banner (Focus, or Alerts already open).
    Collected { id: u32 },
    /// A replacement: update the visible banner or card in place, no second arrival.
    Updated { id: u32 },
}

/// A new arrival takes the banner unless a critical one is holding it.
pub fn takes_banner(showing: Option<Urgency>, incoming: Urgency) -> bool {
    showing != Some(Urgency::Critical) || incoming == Urgency::Critical
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub id: u32,
    pub key: String,
    /// Close with reason 2 after ActionInvoked (false for "resident").
    pub close: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub id: u32,
    pub app: String,
    pub app_key: String,
    pub icon: Option<String>,
    pub when: String,
    pub title: String,
    pub body: Vec<Span>,
    pub buttons: Vec<Button>,
    pub has_default: bool,
    /// Always true: a card is unread until Alerts closes, when it moves to Earlier.
    pub unread: bool,
    pub urgency: Urgency,
    /// The older cards of a collapsed stack, newest first; the head's body reads "and N more".
    pub stacked: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EarlierRow {
    pub id: u32,
    pub icon: Option<String>,
    pub text: String,
    pub when: String,
}

pub fn card(n: &Notification, now: &Stamp) -> Card {
    let (buttons, has_default) = layout_actions(&n.actions);
    Card {
        id: n.id,
        app: n.app.clone(),
        app_key: n.app_key.clone(),
        icon: n.icon.clone(),
        when: relative_time(&n.arrived, now),
        title: n.summary.clone(),
        body: n.body.clone(),
        buttons,
        has_default,
        unread: true,
        urgency: n.urgency,
        stacked: Vec::new(),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotifyModel {
    /// Not yet moved to Earlier, newest first.
    pub cards: Vec<Notification>,
    /// Newest first, today only, at most [`EARLIER_MAX`].
    pub earlier: Vec<Notification>,
    pub open: bool,
    pub expanded: HashSet<String>,
}

impl NotifyModel {
    fn find_mut(&mut self, id: u32) -> Option<&mut Notification> {
        self.cards.iter_mut().chain(self.earlier.iter_mut()).find(|n| n.id == id)
    }

    pub fn get(&self, id: u32) -> Option<&Notification> {
        self.cards.iter().chain(self.earlier.iter()).find(|n| n.id == id)
    }

    /// Notify: a known id updates in place keeping its list and seen state; a new one arrives.
    pub fn notify(&mut self, mut n: Notification, focus: bool) -> Arrival {
        let id = n.id;
        if let Some(existing) = self.find_mut(id) {
            n.seen = existing.seen;
            n.arrived = existing.arrived;
            *existing = n;
            return Arrival::Updated { id };
        }
        n.seen = self.open;
        let urgency = n.urgency;
        self.cards.insert(0, n);
        if self.open || (focus && urgency != Urgency::Critical) {
            Arrival::Collected { id }
        } else {
            Arrival::Banner { id, hold_ms: urgency.banner_ms() }
        }
    }

    /// Drops a notification without a signal (CloseNotification already answered it).
    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.cards.len() + self.earlier.len();
        self.cards.retain(|n| n.id != id);
        self.earlier.retain(|n| n.id != id);
        before != self.cards.len() + self.earlier.len()
    }

    pub fn unread(&self) -> usize {
        self.cards.iter().filter(|n| !n.seen).count()
    }

    /// The rim dot: any unread one that is not the banner on show.
    pub fn dot(&self, banner: Option<u32>) -> bool {
        self.cards.iter().any(|n| !n.seen && Some(n.id) != banner)
    }

    /// How many unread wait behind the rim dot (the banner on show not counted).
    pub fn waiting(&self, banner: Option<u32>) -> usize {
        self.cards.iter().filter(|n| !n.seen && Some(n.id) != banner).count()
    }

    pub fn opened(&mut self) {
        self.open = true;
        for n in &mut self.cards {
            n.seen = true;
        }
    }

    /// Alerts closed: the seen cards move to Earlier. Returns the ids Earlier let go (close reason 4).
    pub fn closed(&mut self, now: &Stamp) -> Vec<u32> {
        self.open = false;
        self.expanded.clear();
        let (seen, unseen): (Vec<_>, Vec<_>) = std::mem::take(&mut self.cards).into_iter().partition(|n| n.seen);
        self.cards = unseen;
        let mut earlier = seen;
        earlier.append(&mut self.earlier);
        self.earlier = earlier;
        self.prune(now)
    }

    /// Earlier keeps today's items, at most 20. Returns the ids it let go (close reason 4).
    pub fn prune(&mut self, now: &Stamp) -> Vec<u32> {
        let mut gone = Vec::new();
        self.earlier.retain(|n| {
            let keep = n.arrived.date == now.date;
            if !keep {
                gone.push(n.id);
            }
            keep
        });
        gone.extend(self.earlier.drain(EARLIER_MAX.min(self.earlier.len())..).map(|n| n.id));
        gone
    }

    /// Clear all empties both lists. Returns every id (close reason 2).
    pub fn clear_all(&mut self) -> Vec<u32> {
        self.expanded.clear();
        self.cards.drain(..).chain(self.earlier.drain(..)).map(|n| n.id).collect()
    }

    /// An action button or "default": the caller emits ActivationToken, ActionInvoked, then closes when asked.
    pub fn invoke(&mut self, id: u32, key: &str) -> Option<Invocation> {
        let n = self.get(id)?;
        if !n.actions.iter().any(|(k, _)| k == key) {
            return None;
        }
        let close = !n.resident;
        if close {
            self.remove(id);
        }
        Some(Invocation { id, key: key.to_string(), close })
    }

    /// A click on a card's body fires "default" when the app offers it.
    pub fn click_body(&mut self, id: u32) -> Option<Invocation> {
        self.invoke(id, DEFAULT_ACTION)
    }

    /// Removes transient notifications past their deadline. Returns their ids (close reason 1).
    pub fn expire(&mut self, now_ms: u64) -> Vec<u32> {
        let due = |n: &Notification| n.deadline_ms().is_some_and(|d| d <= now_ms);
        let gone: Vec<u32> = self.cards.iter().chain(self.earlier.iter()).filter(|n| due(n)).map(|n| n.id).collect();
        self.cards.retain(|n| !due(n));
        self.earlier.retain(|n| !due(n));
        gone
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.cards.iter().chain(self.earlier.iter()).filter_map(Notification::deadline_ms).min()
    }

    pub fn expand(&mut self, app_key: &str) {
        self.expanded.insert(app_key.to_string());
    }

    /// The "No notifications" line: nothing in either list.
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty() && self.earlier.is_empty()
    }

    /// The cards as drawn: two or more from one app collapse into a stack at the newest one's place.
    pub fn view(&self, now: &Stamp) -> Vec<Card> {
        let mut out: Vec<Card> = Vec::new();
        let mut placed: Vec<(String, usize)> = Vec::new();
        for n in &self.cards {
            let c = card(n, now);
            let stackable = !n.app_key.is_empty() && !self.expanded.contains(&n.app_key);
            let head = stackable.then(|| placed.iter().find(|(k, _)| *k == n.app_key).map(|(_, i)| *i)).flatten();
            match head {
                Some(i) => out[i].stacked.push(c),
                None => {
                    if stackable {
                        placed.push((n.app_key.clone(), out.len()));
                    }
                    out.push(c);
                }
            }
        }
        for head in out.iter_mut().filter(|c| !c.stacked.is_empty()) {
            head.body = vec![Span { text: format!("and {} more", head.stacked.len()), bold: false, italic: false }];
            head.buttons.clear();
        }
        out
    }

    pub fn earlier_rows(&self, now: &Stamp) -> Vec<EarlierRow> {
        self.earlier
            .iter()
            .map(|n| EarlierRow {
                id: n.id,
                icon: n.icon.clone(),
                text: if n.summary.is_empty() { plain(&n.body) } else { n.summary.clone() },
                when: relative_time(&n.arrived, now),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(min: u64) -> Stamp {
        let total = 9 * 60 + min;
        Stamp { unix_ms: 1_700_000_000_000 + min * 60_000, date: (2026, 11, 27), hour: (total / 60) as u32, minute: (total % 60) as u32 }
    }

    fn note(id: u32, app: &str, min: u64) -> Notification {
        Notification::new(id, app, &format!("{app} {id}"), at(min))
    }

    fn s(text: &str, bold: bool, italic: bool) -> Span {
        Span { text: text.to_string(), bold, italic }
    }

    fn acts(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect()
    }

    #[test]
    fn markup_bold_italic_become_runs() {
        assert_eq!(
            parse_markup("Hi <b>Wanjiru</b>, <i>see <b>this</b></i>."),
            vec![s("Hi ", false, false), s("Wanjiru", true, false), s(", ", false, false), s("see ", false, true), s("this", true, true), s(".", false, false)]
        );
    }

    #[test]
    fn markup_strips_other_tags_and_decodes_entities() {
        assert_eq!(
            plain(&parse_markup(r#"<a href="x">link</a> <u>u</u><img src="a.png" alt="pic"/> &amp; &lt;3 &#233;&#x41;"#)),
            "link u & <3 éA"
        );
        assert_eq!(plain(&parse_markup("a < b && c &bogus; d")), "a < b && c &bogus; d");
        assert_eq!(parse_markup("<B>loud</B> quiet"), vec![s("loud", true, false), s(" quiet", false, false)]);
        assert_eq!(parse_markup("</b>stray"), vec![s("stray", false, false)]);
        assert_eq!(parse_markup(""), vec![]);
    }

    #[test]
    fn relative_time_buckets() {
        assert_eq!(relative_time(&at(0), &at(0)), "now");
        assert_eq!(relative_time(&at(0), &Stamp { unix_ms: at(0).unix_ms + 59_999, ..at(0) }), "now");
        assert_eq!(relative_time(&at(0), &at(1)), "1 min");
        assert_eq!(relative_time(&at(0), &at(59)), "59 min");
        assert_eq!(relative_time(&at(3), &at(63)), "09:03");
        assert_eq!(relative_time(&at(5), &at(4)), "now", "a clock step backwards reads as now");
    }

    #[test]
    fn actions_layout_primary_secondary_max_three_no_default() {
        let (buttons, default) = layout_actions(&acts(&[("default", "Open"), ("reply", "Reply"), ("later", "Tonight"), ("mute", "Mute"), ("x", "Extra")]));
        assert!(default);
        assert_eq!(buttons.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(), ["Reply", "Tonight", "Mute"]);
        let (buttons, default) = layout_actions(&acts(&[("ok", "")]));
        assert!(!default);
        assert_eq!(buttons[0].label, "ok", "an empty label falls back to the key");
        let flat: Vec<String> = ["a", "A", "b"].iter().map(|v| v.to_string()).collect();
        assert_eq!(pair_actions(&flat), acts(&[("a", "A")]));
    }

    #[test]
    fn arrivals_banner_focus_and_critical() {
        let mut m = NotifyModel::default();
        assert_eq!(m.notify(note(1, "Messages", 0), false), Arrival::Banner { id: 1, hold_ms: 4000.0 });
        assert_eq!(m.notify(note(2, "Messages", 0), true), Arrival::Collected { id: 2 }, "Focus collects silently");
        let critical = Notification { urgency: Urgency::Critical, ..note(3, "System", 0) };
        assert_eq!(m.notify(critical, true), Arrival::Banner { id: 3, hold_ms: 10_000.0 }, "critical breaks Focus");
        assert_eq!(m.unread(), 3);
        assert!(m.dot(Some(3)));
        assert!(takes_banner(Some(Urgency::Normal), Urgency::Normal));
        assert!(!takes_banner(Some(Urgency::Critical), Urgency::Normal));
        assert!(takes_banner(Some(Urgency::Critical), Urgency::Critical));
    }

    #[test]
    fn the_dot_waits_for_the_banner_to_fold() {
        let mut m = NotifyModel::default();
        m.notify(note(1, "Messages", 0), false);
        assert!(!m.dot(Some(1)), "the only unread one is on the banner");
        assert!(m.dot(None), "folded: the dot shows");
        m.notify(note(2, "Messages", 1), true);
        assert_eq!((m.waiting(Some(1)), m.waiting(None)), (1, 2));
    }

    #[test]
    fn replaces_id_updates_in_place() {
        let mut m = NotifyModel::default();
        m.notify(note(1, "Downloads", 0), false);
        m.notify(note(2, "Messages", 1), false);
        let update = Notification { summary: "50%".into(), ..note(1, "Downloads", 5) };
        assert_eq!(m.notify(update, false), Arrival::Updated { id: 1 });
        assert_eq!(m.cards.len(), 2);
        assert_eq!((m.cards[1].id, m.cards[1].summary.as_str()), (1, "50%"), "keeps its place");
        assert_eq!(m.cards[1].arrived, at(0), "keeps its arrival time");
        m.opened();
        m.closed(&at(6));
        let update = Notification { summary: "done".into(), ..note(1, "Downloads", 7) };
        assert_eq!(m.notify(update, false), Arrival::Updated { id: 1 });
        assert!(m.cards.is_empty(), "an Earlier item is updated where it is");
        assert_eq!(m.earlier.iter().find(|n| n.id == 1).unwrap().summary, "done");
    }

    #[test]
    fn seen_and_earlier_transitions() {
        let mut m = NotifyModel::default();
        m.notify(note(1, "A", 0), false);
        m.notify(note(2, "B", 1), false);
        m.opened();
        assert_eq!(m.unread(), 0, "opening marks seen");
        assert!(!m.dot(None));
        assert!(m.view(&at(2)).iter().all(|c| c.unread), "drawn at the unread weight while open");
        assert_eq!(m.notify(note(3, "C", 2), false), Arrival::Collected { id: 3 }, "no banner while Alerts is open");
        assert!(m.cards[0].seen);
        assert_eq!(m.closed(&at(3)), Vec::<u32>::new());
        assert!(m.cards.is_empty());
        assert_eq!(m.earlier.iter().map(|n| n.id).collect::<Vec<_>>(), [3, 2, 1], "newest first");
        m.notify(note(4, "D", 4), false);
        assert_eq!(m.cards.len(), 1);
        let rows = m.earlier_rows(&at(70));
        assert_eq!((rows[2].text.as_str(), rows[2].when.as_str()), ("A 1", "09:00"));
    }

    #[test]
    fn earlier_keeps_today_and_twenty() {
        let mut m = NotifyModel::default();
        let yesterday = Stamp { date: (2026, 11, 26), ..at(0) };
        m.earlier.push(Notification::new(100, "Old", "old", yesterday));
        for id in 1..=25 {
            m.notify(note(id, "A", id as u64), false);
        }
        m.opened();
        let gone = m.closed(&at(30));
        assert_eq!(m.earlier.len(), EARLIER_MAX);
        assert_eq!(m.earlier[0].id, 25);
        assert_eq!(gone, [100, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn prune_alone_rolls_earlier_over_at_midnight() {
        let mut m = NotifyModel::default();
        m.notify(note(1, "A", 0), false);
        m.opened();
        m.closed(&at(1));
        m.notify(note(2, "B", 2), false);
        assert_eq!(m.prune(&at(3)), Vec::<u32>::new(), "same day keeps everything");
        let tomorrow = Stamp { date: (2026, 11, 28), ..at(0) };
        assert_eq!(m.prune(&tomorrow), [1], "only Earlier rolls over; cards stay");
        assert!(m.earlier.is_empty());
        assert_eq!(m.cards.len(), 1);
    }

    #[test]
    fn clear_all_closes_both_lists() {
        let mut m = NotifyModel::default();
        m.notify(note(1, "A", 0), false);
        m.opened();
        m.closed(&at(1));
        m.notify(note(2, "B", 2), false);
        let mut ids = m.clear_all();
        ids.sort();
        assert_eq!(ids, [1, 2]);
        assert!(m.is_empty());
    }

    #[test]
    fn invoking_closes_unless_resident() {
        let mut m = NotifyModel::default();
        m.notify(Notification { actions: acts(&[("default", ""), ("reply", "Reply")]), ..note(1, "Chat", 0) }, false);
        m.notify(Notification { actions: acts(&[("pause", "Pause")]), resident: true, ..note(2, "Music", 0) }, false);
        assert_eq!(m.invoke(1, "nope"), None, "unknown keys are ignored");
        assert_eq!(m.invoke(2, "pause"), Some(Invocation { id: 2, key: "pause".into(), close: false }));
        assert!(m.get(2).is_some(), "resident stays");
        assert_eq!(m.click_body(2), None, "no default: a body click does nothing");
        assert_eq!(m.click_body(1), Some(Invocation { id: 1, key: "default".into(), close: true }));
        assert!(m.get(1).is_none());
    }

    #[test]
    fn close_notification_removes_silently() {
        let mut m = NotifyModel::default();
        m.notify(note(1, "A", 0), false);
        assert!(m.remove(1));
        assert!(!m.remove(1));
        assert_eq!(m.unread(), 0);
    }

    #[test]
    fn transient_expiry_only_with_the_hint_and_never_before_the_banner() {
        let mut m = NotifyModel::default();
        m.notify(Notification { expire_timeout: 1000, ..note(1, "Plain", 0) }, false);
        m.notify(Notification { expire_timeout: 1000, transient: true, ..note(2, "Short", 0) }, false);
        m.notify(Notification { expire_timeout: 8000, transient: true, ..note(3, "Long", 0) }, false);
        m.notify(Notification { expire_timeout: -1, transient: true, urgency: Urgency::Critical, ..note(4, "Crit", 0) }, false);
        m.notify(Notification { expire_timeout: 0, transient: true, ..note(5, "Never", 0) }, false);
        let t0 = at(0).unix_ms;
        assert_eq!(m.next_deadline(), Some(t0 + 4000));
        assert_eq!(m.expire(t0 + 3999), Vec::<u32>::new(), "1s timeout still waits for the 4s banner");
        assert_eq!(m.expire(t0 + 4000), [2]);
        assert_eq!(m.expire(t0 + 8000), [3]);
        assert_eq!(m.expire(t0 + 10_000), [4]);
        assert_eq!(m.expire(t0 + 3_600_000), Vec::<u32>::new());
        assert_eq!(m.cards.iter().map(|n| n.id).collect::<Vec<_>>(), [5, 1]);
        assert_eq!(m.next_deadline(), None);
    }

    #[test]
    fn same_app_stacks_newest_on_top() {
        let mut m = NotifyModel::default();
        m.notify(note(1, "Downloads", 0), false);
        m.notify(note(2, "Messages", 1), false);
        m.notify(note(3, "Downloads", 2), false);
        m.notify(Notification { actions: acts(&[("open", "Open")]), ..note(4, "Downloads", 3) }, false);
        let view = m.view(&at(15));
        assert_eq!(view.len(), 2);
        let stack = &view[0];
        assert_eq!((stack.id, stack.title.as_str(), stack.when.as_str()), (4, "Downloads 4", "12 min"));
        assert_eq!(stack.stacked.iter().map(|c| c.id).collect::<Vec<_>>(), [3, 1]);
        assert_eq!(plain(&stack.body), "and 2 more");
        assert!(stack.buttons.is_empty(), "a collapsed stack draws no buttons");
        assert_eq!(view[1].id, 2);
        m.expand("downloads");
        let view = m.view(&at(15));
        assert_eq!(view.iter().map(|c| c.id).collect::<Vec<_>>(), [4, 3, 2, 1]);
        assert_eq!(view[0].buttons.len(), 1);
        m.opened();
        m.closed(&at(16));
        assert!(m.expanded.is_empty(), "stacks collapse again on close");
    }

    #[test]
    fn a_single_card_is_not_a_stack() {
        let mut m = NotifyModel::default();
        m.notify(Notification { body: parse_markup("<b>hi</b>"), ..note(1, "Messages", 0) }, false);
        let view = m.view(&at(0));
        assert!(view[0].stacked.is_empty());
        assert_eq!(view[0].body, vec![s("hi", true, false)]);
        assert_eq!(view[0].when, "now");
    }

    #[test]
    fn urgency_bytes() {
        assert_eq!(Urgency::from_byte(0), Urgency::Low);
        assert_eq!(Urgency::from_byte(1), Urgency::Normal);
        assert_eq!(Urgency::from_byte(2), Urgency::Critical);
        assert_eq!(Urgency::from_byte(9), Urgency::Normal);
    }

    #[test]
    fn stamps_carry_local_fields() {
        let s = Stamp::at(0);
        assert!(s.hour < 24 && s.minute < 60);
        assert!(Stamp::now().date.0 >= 2024);
    }
}
