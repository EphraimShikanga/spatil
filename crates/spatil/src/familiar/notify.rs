//! Wires the notification server and its model into Alerts, Arrival, the rim dot and Focus.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::Duration;

use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::channel::{Event, channel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use spatil_config::SpatilConfig;

use crate::hud::canvas::Run;
use crate::familiar::card::Panel;
use crate::familiar::sample::{Alert, EarlierAlert};
use crate::services::notifications::{self, CloseReason, IconPixmap, Incoming, NotifyEvent, NotifyRequest};
use crate::services::notify_model::{self, Arrival, Card, Notification, NotifyModel, Span, Stamp, Urgency};
use crate::state::SpatilState;

const BODY_SIZE: f32 = 12.0;
const BODY_WIDTH: f32 = 282.0;
const BODY_LINES: usize = 2;
const ICON_KEY: &str = "dest:notify:";

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Status {
    #[default]
    Unheard,
    Owner,
    Absent(Option<String>),
}

#[derive(Default)]
pub struct NotifyLive {
    pub model: NotifyModel,
    pub status: Status,
    requests: Option<Sender<NotifyRequest>>,
    claimed: bool,
    /// Bodies fitted to two lines with an ellipsis, by id.
    fitted: HashMap<u32, Vec<Span>>,
    /// Decoded app icons by name, re-uploaded whenever the renderer lost them.
    icons: HashMap<String, IconPixmap>,
    expiry: Option<(u64, RegistrationToken)>,
    /// The rim-dot count last written, so stage 1's IPC override holds until the model changes.
    waiting: Option<usize>,
    /// The cards as last drawn: a click's index means these, even if a Notify has since
    /// put a new card on top.
    pub drawn: Vec<notify_model::Card>,
}

impl NotifyLive {
    pub fn live(&self) -> bool {
        self.status == Status::Owner
    }

    pub fn absent_line(&self) -> String {
        match &self.status {
            Status::Absent(owner) => notifications::absent_line(owner.as_deref()),
            _ => notifications::absent_line(None),
        }
    }

    fn send(&self, request: NotifyRequest) {
        if let Some(tx) = &self.requests {
            let _ = tx.send(request);
        }
    }

    fn closed(&self, ids: Vec<u32>, reason: CloseReason) {
        if !ids.is_empty() {
            self.send(NotifyRequest::Closed { ids, reason });
        }
    }
}

impl SpatilState {
    /// A closed notification takes its banner with it.
    fn notifications_gone(&mut self, ids: &[u32]) {
        for id in ids {
            self.notify.fitted.remove(id);
        }
        if self.banner.arrival.as_ref().is_some_and(|(a, _)| a.id != 0 && ids.contains(&a.id)) {
            self.banner.arrival = None;
        }
    }

    fn close_notifications(&mut self, ids: Vec<u32>, reason: CloseReason) {
        self.notifications_gone(&ids);
        self.notify.closed(ids, reason);
    }
}

/// Spatil owns the name with Familiar shown, on DRM, or nested only with `--own-notifications`.
pub fn wants_claim(nested: bool, own_flag: bool, familiar_enabled: bool) -> bool {
    familiar_enabled && (!nested || own_flag)
}

fn claim_now(config: &SpatilConfig) -> bool {
    let nested = crate::backend::select() == crate::backend::Backend::Winit;
    wants_claim(nested, std::env::args().any(|a| a == "--own-notifications"), config.shell.familiar_enabled)
}

const MAX_ICON_BYTES: u64 = 1 << 20;

fn load_icon(name: &str) -> Option<IconPixmap> {
    use crate::services::tray::icon;
    let path = icon::resolve(name, None)?;
    // Decoding runs inside the D-Bus handler, and app_icon can name any file the sender likes.
    if std::fs::metadata(&path).ok()?.len() > MAX_ICON_BYTES {
        tracing::info!("notifications: {} is too large for an icon", path.display());
        return None;
    }
    let mut pixmap = icon::decode(&path)?;
    if icon::is_symbolic(&path) {
        icon::tint(&mut pixmap, crate::services::tray::icon::SYMBOLIC_TINT);
    }
    Some(IconPixmap { width: pixmap.width, height: pixmap.height, bgra: pixmap.bgra })
}

/// The spans with the first `chars` characters kept, an ellipsis appended when cut.
fn truncate(spans: &[Span], chars: usize) -> Vec<Span> {
    let mut left = chars;
    let mut out: Vec<Span> = Vec::new();
    for span in spans {
        if left == 0 {
            break;
        }
        let text: String = span.text.chars().take(left).collect();
        left -= text.chars().count();
        out.push(Span { text, ..span.clone() });
    }
    while let Some(last) = out.last_mut() {
        let trimmed = last.text.trim_end().len();
        last.text.truncate(trimmed);
        if !last.text.is_empty() {
            last.text.push('…');
            break;
        }
        out.pop();
    }
    out
}

pub fn markup_runs(spans: &[Span], color: [f32; 4]) -> Vec<Run> {
    spans
        .iter()
        .map(|s| {
            let weight = if s.bold { 700 } else { 400 };
            Run::text(s.text.clone(), if s.italic { weight | crate::hud::text::ITALIC } else { weight }, color)
        })
        .collect()
}

fn lines(spans: &[Span], font: &str) -> usize {
    crate::hud::canvas::layout_flow(&markup_runs(spans, [1.0; 4]), font, BODY_SIZE, BODY_WIDTH).last().map_or(0, |f| f.line + 1)
}

/// At most two lines, cut with an ellipsis at the longest prefix that still fits.
fn fit_body(spans: &[Span], font: &str) -> Vec<Span> {
    let flat: Vec<Span> = spans.iter().map(|s| Span { text: s.text.replace(['\n', '\t'], " "), ..s.clone() }).collect();
    if lines(&flat, font) <= BODY_LINES {
        return flat;
    }
    let total: usize = flat.iter().map(|s| s.text.chars().count()).sum();
    let (mut lo, mut hi) = (0, total);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if lines(&truncate(&flat, mid), font) <= BODY_LINES {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    truncate(&flat, lo)
}

fn notification(incoming: Incoming) -> Notification {
    Notification {
        app: incoming.app,
        app_key: incoming.app_key,
        icon: incoming.icon,
        body: notify_model::parse_markup(&incoming.body),
        actions: notify_model::pair_actions(&incoming.actions),
        urgency: Urgency::from_byte(incoming.urgency),
        resident: incoming.resident,
        transient: incoming.transient,
        expire_timeout: incoming.expire_timeout,
        ..Notification::new(incoming.id, "", &incoming.summary, Stamp::at(incoming.arrived_ms))
    }
}

fn until_midnight(now: &Stamp) -> Duration {
    let secs = (now.hour * 3600 + now.minute * 60) as u64 + (now.unix_ms / 1000) % 60;
    Duration::from_secs(86_400u64.saturating_sub(secs) + 1)
}

pub fn init_notifications(state: &mut SpatilState) {
    let (tx, rx) = channel::<NotifyEvent>();
    let inserted = state.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(event) = event {
            state.on_notify_event(event);
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the notifications event source: {err}");
        return;
    }
    let claim = claim_now(&state.config);
    state.notify.claimed = claim;
    state.notify.requests = notifications::spawn(tx, claim, load_icon);
    let midnight = Timer::from_duration(until_midnight(&Stamp::now()));
    let _ = state.loop_handle.insert_source(midnight, |_, _, state: &mut SpatilState| {
        let now = Stamp::now();
        let gone = state.notify.model.prune(&now);
        state.close_notifications(gone, CloseReason::Undefined);
        TimeoutAction::ToDuration(until_midnight(&now))
    });
}

impl SpatilState {
    fn on_notify_event(&mut self, event: NotifyEvent) {
        match event {
            NotifyEvent::Owner => self.notify.status = Status::Owner,
            NotifyEvent::Absent(owner) => self.notify.status = Status::Absent(owner),
            NotifyEvent::Closed(id) => {
                self.notify.model.remove(id);
                self.notifications_gone(&[id]);
            }
            NotifyEvent::Notify(mut incoming) => {
                if let (Some(name), Some(pixmap)) = (incoming.icon.clone(), incoming.pixmap.take()) {
                    self.notify.icons.entry(name).or_insert(pixmap);
                }
                let n = notification(incoming);
                let font = self.config.shell.font.clone();
                self.notify.fitted.insert(n.id, fit_body(&n.body, &font));
                let urgency = n.urgency;
                match self.notify.model.notify(n, self.agent.focus) {
                    Arrival::Banner { id, hold_ms } => {
                        let showing = self.banner.arrival.as_ref().and_then(|(a, _)| self.notify.model.get(a.id)).map(|n| n.urgency);
                        if notify_model::takes_banner(showing, urgency)
                            && let Some(alert) = self.live_alert(id)
                        {
                            self.banner.arrival = Some((alert, 0.0));
                            self.banner.arrival_hold_ms = hold_ms;
                        }
                    }
                    Arrival::Updated { id } => {
                        if self.banner.arrival.as_ref().is_some_and(|(a, _)| a.id == id)
                            && let Some(alert) = self.live_alert(id)
                            && let Some((shown, _)) = self.banner.arrival.as_mut()
                        {
                            *shown = alert;
                        }
                    }
                    Arrival::Collected { .. } => {}
                }
                self.arm_notification_expiry();
            }
        }
    }

    /// A config reload: "Use my own shell instead" releases the name, turning it off claims it again.
    pub fn notify_config_changed(&mut self, config: &SpatilConfig) {
        let claim = claim_now(config);
        if self.notify.requests.is_some() && claim != self.notify.claimed {
            self.notify.claimed = claim;
            self.notify.send(NotifyRequest::Claim(claim));
        }
    }

    fn arm_notification_expiry(&mut self) {
        let next = self.notify.model.next_deadline();
        if self.notify.expiry.as_ref().map(|(d, _)| *d) == next {
            return;
        }
        if let Some((_, token)) = self.notify.expiry.take() {
            self.loop_handle.remove(token);
        }
        let Some(deadline) = next else { return };
        let wait = Duration::from_millis(deadline.saturating_sub(Stamp::now().unix_ms));
        let token = self.loop_handle.insert_source(Timer::from_duration(wait), |_, _, state: &mut SpatilState| {
            state.notify.expiry = None;
            let gone = state.notify.model.expire(Stamp::now().unix_ms);
            state.close_notifications(gone, CloseReason::Expired);
            state.arm_notification_expiry();
            TimeoutAction::Drop
        });
        if let Ok(token) = token {
            self.notify.expiry = Some((deadline, token));
        }
    }

    /// Per frame: Alerts' seen/Earlier transitions, the rim dot, and the app icons' textures.
    pub fn tick_notifications(&mut self) {
        if self.panel_source(Panel::Alerts) != crate::familiar::sample::Source::Live {
            return;
        }
        let visible = self.orb_expanded() && self.card.top() == Panel::Alerts;
        if visible && !self.notify.model.open {
            self.notify.model.opened();
            let gone = self.notify.model.prune(&Stamp::now());
            self.close_notifications(gone, CloseReason::Undefined);
        } else if !visible && self.notify.model.open {
            let gone = self.notify.model.closed(&Stamp::now());
            self.close_notifications(gone, CloseReason::Undefined);
        }
        let banner = self.banner.arrival.as_ref().map(|(a, _)| a.id).filter(|id| *id != 0);
        let waiting = self.notify.model.waiting(banner);
        if self.notify.waiting != Some(waiting) {
            self.notify.waiting = Some(waiting);
            self.agent.alerts = waiting as u32;
        }
        for (name, pixmap) in &self.notify.icons {
            let key = format!("{ICON_KEY}{name}");
            if !self.wgpu_state.hud.has_tray_icon(&key) {
                self.wgpu_state.hud.upload_tray_icon(key, pixmap.width, pixmap.height, &pixmap.bgra);
            }
        }
    }

    fn pixmap_key(&self, icon: &Option<String>) -> Option<String> {
        icon.as_ref().filter(|name| self.notify.icons.contains_key(*name)).map(|name| format!("{ICON_KEY}{name}"))
    }

    fn alert_of(&self, card: &Card) -> Alert {
        let stacked: Vec<Alert> = card.stacked.iter().map(|c| self.alert_of(c)).collect();
        let markup = if stacked.is_empty() { self.notify.fitted.get(&card.id).cloned().unwrap_or_else(|| card.body.clone()) } else { Vec::new() };
        Alert {
            id: card.id,
            app: card.app.clone(),
            icon: notify_model::FALLBACK_ICON,
            pixmap: self.pixmap_key(&card.icon),
            when: card.when.clone(),
            title: card.title.clone(),
            body: notify_model::plain(if stacked.is_empty() { &markup } else { &card.body }),
            actions: card.buttons.iter().map(|b| b.label.clone()).collect(),
            unread: card.unread,
            stacked,
            preview: None,
            markup,
        }
    }

    fn live_alert(&self, id: u32) -> Option<Alert> {
        let n = self.notify.model.get(id)?;
        Some(self.alert_of(&notify_model::card(n, &Stamp::now())))
    }

    /// The Alerts cards: the live model's when Live, the demo's otherwise.
    pub fn alert_cards(&self) -> Vec<Alert> {
        match self.panel_source(Panel::Alerts) {
            crate::familiar::sample::Source::Live => self.notify.model.view(&Stamp::now()).iter().map(|c| self.alert_of(c)).collect(),
            crate::familiar::sample::Source::Demo => self.demo.alerts.clone(),
            crate::familiar::sample::Source::Absent => Vec::new(),
        }
    }

    pub fn earlier_rows(&self) -> Vec<EarlierAlert> {
        match self.panel_source(Panel::Alerts) {
            crate::familiar::sample::Source::Live => self
                .notify
                .model
                .earlier_rows(&Stamp::now())
                .into_iter()
                .map(|r| EarlierAlert { icon: notify_model::FALLBACK_ICON, pixmap: self.pixmap_key(&r.icon), text: r.text, when: r.when })
                .collect(),
            crate::familiar::sample::Source::Demo => self.demo.earlier.clone(),
            crate::familiar::sample::Source::Absent => Vec::new(),
        }
    }

    /// An action button or the card body: ActivationToken, ActionInvoked, then the close.
    pub fn notification_invoke(&mut self, id: u32, key: &str) {
        let Some(invocation) = self.notify.model.invoke(id, key) else { return };
        let (token, _) = self.xdg_activation_state.create_external_token(None);
        let token = token.as_str().to_string();
        if invocation.close {
            self.notifications_gone(&[id]);
        }
        self.notify.send(NotifyRequest::Invoke { id, key: invocation.key, token: Some(token), close: invocation.close });
        self.arm_notification_expiry();
    }

    /// The card drawn at `index`, if it is still in the model.
    fn drawn_card(&self, index: usize) -> Option<notify_model::Card> {
        self.notify.drawn.get(index).filter(|c| self.notify.model.get(c.id).is_some()).cloned()
    }

    pub fn notification_action(&mut self, index: usize, action: usize) {
        let Some(card) = self.drawn_card(index) else { return };
        if let Some(button) = card.buttons.get(action) {
            self.notification_invoke(card.id, &button.key.clone());
        }
    }

    pub fn notification_body(&mut self, index: usize) {
        let Some(card) = self.drawn_card(index) else { return };
        if card.has_default {
            self.notification_invoke(card.id, notify_model::DEFAULT_ACTION);
        }
    }

    pub fn notification_expand(&mut self, index: usize) {
        if let Some(card) = self.drawn_card(index) {
            self.notify.model.expand(&card.app_key);
        }
    }

    pub fn clear_notifications(&mut self) {
        let ids = self.notify.model.clear_all();
        self.close_notifications(ids, CloseReason::Dismissed);
        self.arm_notification_expiry();
    }

    /// `familiar_notification`: "invoke <id> <key>" or "clear", the same paths as the card's.
    pub fn notification_command(&mut self, text: &str) {
        let mut words = text.split_whitespace();
        match (words.next(), words.next().and_then(|w| w.parse::<u32>().ok()), words.next()) {
            (Some("invoke"), Some(id), Some(key)) => self.notification_invoke(id, key),
            (Some("clear"), ..) => self.clear_notifications(),
            _ => tracing::warn!("familiar_notification needs text: invoke <id> <key> | clear; got {text:?}"),
        }
    }

    /// A notice from Spatil itself, through the notifications worker like any other.
    pub fn post_own_notice(&mut self, summary: &str, body: &str) {
        let sent = self.notify.requests.as_ref().is_some_and(|tx| {
            tx.send(NotifyRequest::Post { summary: summary.to_string(), body: body.to_string() }).is_ok()
        });
        if !sent {
            tracing::info!("no notifications worker to show {summary:?}: {body}");
        }
    }

    pub fn notify_report(&self) -> serde_json::Value {
        let source = match self.panel_source(Panel::Alerts) {
            crate::familiar::sample::Source::Live => "live",
            crate::familiar::sample::Source::Demo => "demo",
            crate::familiar::sample::Source::Absent => "absent",
        };
        let row = |n: &Notification| serde_json::json!({ "id": n.id, "app": n.app, "summary": n.summary, "seen": n.seen });
        serde_json::json!({
            "source": source,
            "absent": (source == "absent").then(|| self.notify.absent_line()),
            "cards": self.notify.model.cards.iter().map(row).collect::<Vec<_>>(),
            "earlier": self.notify.model.earlier.iter().map(row).collect::<Vec<_>>(),
            "open": self.notify.model.open,
            "banner": self.banner.arrival.as_ref().map(|(a, _)| a.id),
            "banner_hold_ms": self.banner.arrival_hold_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, bold: bool) -> Span {
        Span { text: text.to_string(), bold, italic: false }
    }

    #[test]
    fn claim_follows_the_backend_the_flag_and_the_own_shell_setting() {
        assert!(wants_claim(false, false, true), "DRM claims");
        assert!(!wants_claim(true, false, true), "nested only watches");
        assert!(wants_claim(true, true, true), "nested with --own-notifications claims");
        assert!(!wants_claim(false, true, false), "never under 'Use my own shell instead'");
    }

    #[test]
    fn truncation_keeps_runs_and_ends_in_an_ellipsis() {
        let spans = [span("Hello ", false), span("bold", true), span(" world", false)];
        assert_eq!(truncate(&spans, 8), vec![span("Hello ", false), span("bo…", true)]);
        assert_eq!(truncate(&spans, 6), vec![span("Hello…", false)], "no dangling space before the ellipsis");
        assert_eq!(truncate(&spans, 0), Vec::<Span>::new());
    }

    #[test]
    fn a_long_body_fits_two_lines() {
        crate::hud::text::ensure_fonts();
        if !crate::hud::text::fonts_available() {
            return;
        }
        let font = "Noto Sans";
        let long = [span(&"word ".repeat(80), false), span("end", true)];
        let fitted = fit_body(&long, font);
        assert!(lines(&fitted, font) <= BODY_LINES);
        assert!(notify_model::plain(&fitted).ends_with('…'));
        let short = [span("short\nbody", false)];
        assert_eq!(fit_body(&short, font), vec![span("short body", false)]);
    }

    #[test]
    fn midnight_is_counted_from_local_time() {
        let stamp = Stamp { unix_ms: 59_000, date: (2026, 11, 29), hour: 23, minute: 59 };
        assert_eq!(until_midnight(&stamp), Duration::from_secs(2));
    }
}
