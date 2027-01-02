//! Wires the notification server and its model into Alerts, Arrival, the rim dot and Focus.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::Duration;

use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::channel::{Event, channel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use spatil_config::SpatilConfig;
use spatil_services::notifications::{self, CloseReason, IconPixmap, Incoming, NotifyEvent, NotifyRequest};
use spatil_services::notify_model::{self, Arrival, Card, Notification, NotifyModel, Stamp, Urgency};
use spatil_shell::markup::{self, Span};
use spatil_shell::system;

use crate::shell::card::Panel;
use crate::shell::sample::{Alert, EarlierAlert};
use crate::state::SpatilState;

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
    /// What a click on one of Spatil's own opens, by id.
    opens: HashMap<u32, std::path::PathBuf>,
    /// Decoded app icons by name, re-uploaded whenever the renderer lost them.
    icons: HashMap<String, IconPixmap>,
    expiry: Option<(u64, RegistrationToken)>,
    /// The battery's warning under Alerts, by id.
    battery: Option<u32>,
    /// The rim-dot count last written, so a count set over IPC holds until the model changes.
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
            self.notify.opens.remove(id);
        }
        if self.shell.banner.arrival.as_ref().is_some_and(|(a, _)| a.id != 0 && ids.contains(&a.id)) {
            self.shell.banner.arrival = None;
        }
    }

    fn close_notifications(&mut self, ids: Vec<u32>, reason: CloseReason) {
        self.notifications_gone(&ids);
        self.notify.closed(ids, reason);
    }
}

/// Spatil owns the name with the shell shown, on DRM, or nested only with `--own-notifications`.
pub fn wants_claim(nested: bool, own_flag: bool, orb_enabled: bool) -> bool {
    orb_enabled && (!nested || own_flag)
}

fn claim_now(config: &SpatilConfig) -> bool {
    let nested = !crate::backend::real_session();
    wants_claim(nested, std::env::args().any(|a| a == "--own-notifications"), config.shell.orb_enabled)
}

const MAX_ICON_BYTES: u64 = 1 << 20;

fn load_icon(name: &str) -> Option<IconPixmap> {
    use spatil_services::tray::icon;
    let path = icon::resolve(name, None)?;
    // Decoding runs inside the D-Bus handler, and app_icon can name any file the sender likes.
    if std::fs::metadata(&path).ok()?.len() > MAX_ICON_BYTES {
        tracing::info!("notifications: {} is too large for an icon", path.display());
        return None;
    }
    let mut pixmap = icon::decode(&path)?;
    if icon::is_symbolic(&path) {
        icon::tint(&mut pixmap, spatil_services::tray::icon::SYMBOLIC_TINT);
    }
    Some(IconPixmap { width: pixmap.width, height: pixmap.height, bgra: pixmap.bgra })
}

fn spans(body: &[notify_model::Span]) -> Vec<Span> {
    body.iter().map(|s| Span { text: s.text.clone(), bold: s.bold, italic: s.italic }).collect()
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
        state.wake("a message");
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
                if let Some(file) = incoming.opens.take() {
                    self.notify.opens.insert(incoming.id, file);
                }
                // It has been on the screen, and may be out of date by now.
                let quiet = incoming.battery;
                if quiet && self.shell.low_battery().is_none() {
                    return self.notify.closed(vec![incoming.id], CloseReason::Dismissed);
                }
                if quiet {
                    self.notify.battery = Some(incoming.id);
                }
                let n = notification(incoming);
                let font = self.shell.theme.font.clone();
                self.notify.fitted.insert(n.id, markup::fit_body(&spans(&n.body), &font));
                let urgency = n.urgency;
                match self.notify.model.notify(n, quiet || self.holds_messages()) {
                    Arrival::Banner { id, hold_ms } => {
                        let showing = self.shell.banner.arrival.as_ref().and_then(|(a, _)| self.notify.model.get(a.id)).map(|n| n.urgency);
                        if notify_model::takes_banner(showing, urgency)
                            && let Some(alert) = self.live_alert(id)
                        {
                            self.shell.banner.arrival = Some((alert, 0.0));
                            self.shell.banner.arrival_hold_ms = hold_ms;
                        }
                    }
                    Arrival::Updated { id } => {
                        if self.shell.banner.arrival.as_ref().is_some_and(|(a, _)| a.id == id)
                            && let Some(alert) = self.live_alert(id)
                            && let Some((shown, _)) = self.shell.banner.arrival.as_mut()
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

    /// Somebody begins to see a whole screen: a message on show goes to the control centre, unless
    /// it is urgent.
    pub(crate) fn hold_a_banner(&mut self) {
        let shown = self.shell.banner.arrival.as_ref().and_then(|(alert, _)| self.notify.model.get(alert.id)).map(|n| n.urgency);
        if self.holds_messages() && shown.is_some_and(|urgency| urgency != Urgency::Critical) {
            self.shell.banner.arrival = None;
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
        if self.shell.sampled || !self.notify.live() {
            return;
        }
        let visible = self.shell.orb_expanded() && self.shell.card.top() == Panel::Alerts;
        if visible && !self.notify.model.open {
            self.notify.model.opened();
            let gone = self.notify.model.prune(&Stamp::now());
            self.close_notifications(gone, CloseReason::Undefined);
        } else if !visible && self.notify.model.open {
            let gone = self.notify.model.closed(&Stamp::now());
            self.close_notifications(gone, CloseReason::Undefined);
        }
        let banner = self.shell.banner.arrival.as_ref().map(|(a, _)| a.id).filter(|id| *id != 0);
        let waiting = self.notify.model.waiting(banner);
        if self.notify.waiting != Some(waiting) {
            self.notify.waiting = Some(waiting);
            self.shell.agent.alerts = waiting as u32;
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
        let markup = if stacked.is_empty() { self.notify.fitted.get(&card.id).cloned().unwrap_or_else(|| spans(&card.body)) } else { Vec::new() };
        Alert {
            id: card.id,
            app: card.app.clone(),
            icon: notify_model::FALLBACK_ICON,
            pixmap: self.pixmap_key(&card.icon),
            when: card.when.clone(),
            title: card.title.clone(),
            body: if stacked.is_empty() { markup.iter().map(|s| s.text.as_str()).collect() } else { notify_model::plain(&card.body) },
            actions: card.buttons.iter().map(|b| b.label.clone()).collect(),
            unread: card.unread,
            stacked,
            preview: None,
            opens: self.notify.opens.contains_key(&card.id),
            markup,
        }
    }

    fn live_alert(&self, id: u32) -> Option<Alert> {
        let n = self.notify.model.get(id)?;
        Some(self.alert_of(&notify_model::card(n, &Stamp::now())))
    }

    /// The Alerts panel's lists, or why there are none.
    pub fn alerts_shown(&self) -> system::Alerts {
        let now = Stamp::now();
        system::Alerts {
            cards: self.notify.drawn.iter().map(|c| self.alert_of(c)).collect(),
            earlier: self
                .notify
                .model
                .earlier_rows(&now)
                .into_iter()
                .map(|r| EarlierAlert { icon: notify_model::FALLBACK_ICON, pixmap: self.pixmap_key(&r.icon), text: r.text, when: r.when })
                .collect(),
            absent: self.notify.absent_line(),
        }
    }

    /// An action button or the card body: ActivationToken, ActionInvoked, then the close.
    pub fn notification_invoke(&mut self, id: u32, key: &str) {
        let Some(invocation) = self.notify.model.invoke(id, key) else { return };
        if let Some(file) = self.notify.opens.get(&id).filter(|_| key == notify_model::DEFAULT_ACTION) {
            crate::shell::calendar::open_link(&file.to_string_lossy());
        }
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

    /// It goes away as if you had read it, with what is stacked under it.
    pub fn notification_clear(&mut self, index: usize) {
        let Some(card) = self.drawn_card(index) else { return };
        let ids: Vec<u32> = std::iter::once(card.id).chain(card.stacked.iter().map(|under| under.id)).collect();
        for id in &ids {
            self.notify.model.remove(*id);
        }
        self.close_notifications(ids, CloseReason::Dismissed);
        self.arm_notification_expiry();
    }

    pub fn clear_notifications(&mut self) {
        let ids = self.notify.model.clear_all();
        self.close_notifications(ids, CloseReason::Dismissed);
        self.arm_notification_expiry();
    }

    /// `notification`: "invoke <id> <key>" or "clear", the same paths as the card's.
    pub fn notification_command(&mut self, text: &str) {
        let mut words = text.split_whitespace();
        match (words.next(), words.next().and_then(|w| w.parse::<u32>().ok()), words.next()) {
            (Some("invoke"), Some(id), Some(key)) => self.notification_invoke(id, key),
            (Some("clear"), ..) => self.clear_notifications(),
            _ => tracing::warn!("notification needs text: invoke <id> <key> | clear; got {text:?}"),
        }
    }

    /// A notice from Spatil itself, through the notifications worker like any other.
    /// A click on it opens `file`.
    pub fn post_own_notice(&mut self, summary: &str, body: &str, file: Option<std::path::PathBuf>) {
        self.post(NotifyRequest::Post { summary: summary.to_string(), body: body.to_string(), opens: file, battery: false });
    }

    /// The battery's warning as a line under Alerts, or nothing of it any more.
    pub(crate) fn battery_notice(&mut self, text: Option<[String; 2]>) {
        if let Some(id) = self.notify.battery.take()
            && self.notify.model.remove(id)
        {
            self.close_notifications(vec![id], CloseReason::Dismissed);
        }
        if let Some([summary, body]) = text {
            self.post(NotifyRequest::Post { summary, body, opens: None, battery: true });
        }
    }

    fn post(&mut self, notice: NotifyRequest) {
        let NotifyRequest::Post { summary, body, .. } = &notice else { return };
        let (summary, body) = (summary.clone(), body.clone());
        let sent = self.notify.requests.as_ref().is_some_and(|tx| tx.send(notice).is_ok());
        if !sent {
            tracing::info!("no notifications worker to show {summary:?}: {body}");
        }
    }

    pub fn notify_report(&self) -> serde_json::Value {
        let source = match self.shell.panel_source(Panel::Alerts) {
            crate::shell::sample::Source::Live => "live",
            crate::shell::sample::Source::Demo => "demo",
            crate::shell::sample::Source::Absent => "absent",
        };
        let row = |n: &Notification| serde_json::json!({ "id": n.id, "app": n.app, "summary": n.summary, "seen": n.seen });
        serde_json::json!({
            "source": source,
            "absent": (source == "absent").then(|| self.notify.absent_line()),
            "cards": self.notify.model.cards.iter().map(row).collect::<Vec<_>>(),
            "earlier": self.notify.model.earlier.iter().map(row).collect::<Vec<_>>(),
            "open": self.notify.model.open,
            "banner": self.shell.banner.arrival.as_ref().map(|(a, _)| a.id),
            "banner_hold_ms": self.shell.banner.arrival_hold_ms,
        })
    }
}

#[cfg(test)]
#[path = "../tests/shell/notify.rs"]
mod tests;
