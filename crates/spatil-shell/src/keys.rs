//! The control centre by keys: who has them, what they are on, and the ring that shows it.

use spatil_hud::canvas::Canvas;
use spatil_hud::widgets::{self, Rect, Stop};

use crate::Shell;
use crate::card::{Destination, Panel, Slider, Target, Toggle};
use crate::scroll::Pass;
use crate::system::Request;

/// The ring has come to the next thing after this.
const SLIDE_MS: f32 = 120.0;
/// What ends this close together is in one row.
const ROW: f32 = 12.0;
const LINED_UP: f32 = 4.0;
/// What touches may overlap by this much and still be beside.
const TOUCH: f32 = 2.0;
/// One key's turn of the map, in degrees.
const TURN: f32 = 15.0;
/// Between an alert's name and the number of its button.
const OF_ALERT: &str = ", button ";
/// Keys kept until the next panel is there to take them.
const WAITING: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKey {
    Next,
    Previous,
    Left,
    Right,
    Up,
    Down,
    Press,
    Delete,
    Menu,
}

/// What a thing in a list is, however the list moves: the number in `Target` is only where it was.
type Name = Option<String>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    target: Target,
    name: Name,
    /// From the top of the whole panel, also where that is scrolled.
    rect: Rect,
}

#[derive(Default)]
pub struct CardKeys {
    has: bool,
    at: Option<Target>,
    name: Name,
    /// Something else than an arrow brought them there.
    jumped: bool,
    /// Everything there was when the panel was last drawn.
    order: Vec<Place>,
    /// The panel that was drawn, and how deep it was.
    panel: Option<(Panel, usize)>,
    /// What led from each panel to the next, with how deep it was.
    trail: Vec<(usize, Target)>,
    waiting: Vec<PanelKey>,
    /// Where the ring belongs, and where it was last drawn.
    place: Option<Rect>,
    ring: Option<Rect>,
    /// Where the ring comes from, and for how long.
    slides: Option<(Rect, f32)>,
}

impl CardKeys {
    pub(crate) fn let_go(&mut self) {
        *self = Self::default();
    }
}

/// Where `key` leads from `at` among `stops`. Into a row of several it is to the one straight on, then to the
/// `chosen` one, then to the nearest.
pub(crate) fn led_to(stops: &[(Target, Rect)], at: &Target, chosen: &[Target], key: PanelKey) -> Option<Target> {
    let place = stops.iter().position(|(stop, _)| stop == at)?;
    let len = stops.len();
    let from = stops[place].1;
    let (right, bottom) = (|r: Rect| r[0] + r[2], |r: Rect| r[1] + r[3]);
    let within = |a: Rect, b: Rect| a != b && a[0] >= b[0] && a[1] >= b[1] && right(a) <= right(b) && bottom(a) <= bottom(b);
    match key {
        PanelKey::Next => return Some(stops[(place + 1) % len].0.clone()),
        PanelKey::Previous => return Some(stops[(place + len - 1) % len].0.clone()),
        PanelKey::Left | PanelKey::Right => {
            let gap = |r: Rect| if key == PanelKey::Left { from[0] - right(r) } else { r[0] - right(from) };
            let level = |r: Rect| bottom(r).min(bottom(from)) - r[1].max(from[1]) > r[3].min(from[3]) * 0.5;
            let beside = stops.iter().filter(|(stop, r)| stop != at && level(*r) && gap(*r) >= -TOUCH);
            return beside.min_by(|(_, a), (_, b)| gap(*a).total_cmp(&gap(*b))).map(|(stop, _)| stop.clone());
        }
        PanelKey::Up | PanelKey::Down => {}
        _ => return None,
    }
    let up = key == PanelKey::Up;
    let gap = |r: Rect| if up { from[1] - bottom(r) } else { r[1] - bottom(from) };
    // First what lies in this, such as an alert's buttons, and from there the alert itself.
    let nested = |r: Rect| if up { within(from, r) } else { within(r, from) };
    let first = |a: Rect, b: Rect| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0]));
    if let Some((stop, _)) = stops.iter().filter(|(_, r)| nested(*r)).min_by(|(_, a), (_, b)| first(*a, *b)) {
        return Some(stop.clone());
    }
    let ahead: Vec<&(Target, Rect)> = stops.iter().filter(|(stop, r)| stop != at && gap(*r) >= -TOUCH).collect();
    let nearest = ahead.iter().map(|(_, r)| gap(*r)).min_by(f32::total_cmp)?;
    let mut row: Vec<&(Target, Rect)> = ahead.into_iter().filter(|(_, r)| gap(*r) <= nearest + ROW).collect();
    // What lies in something else is reached from there.
    let all = row.clone();
    row.retain(|(_, r)| !all.iter().any(|(_, other)| within(*r, *other)));
    let middle = |r: Rect| r[0] + r[2] * 0.5;
    let off = |r: Rect| (middle(r) - middle(from)).abs();
    let apart = |r: Rect| (r[0] - right(from)).max(from[0] - right(r)).max(0.0);
    let straight = row.iter().find(|(_, r)| off(*r) < LINED_UP);
    let known = row.iter().find(|(stop, _)| chosen.contains(stop));
    let close = row.iter().min_by(|(_, a), (_, b)| apart(*a).total_cmp(&apart(*b)).then(off(*a).total_cmp(&off(*b))));
    straight.or(known).or(close).map(|(stop, _)| stop.clone())
}

/// What is there in place of what is gone: what came after it, or before it.
fn beside(order: &[Place], at: &Target, name: &Name, now: &[Place]) -> Option<Target> {
    let gone = order.iter().position(|place| place.target == *at && place.name == *name)?;
    let (before, after) = order.split_at(gone);
    after.iter().skip(1).chain(before.iter().rev()).find_map(|place| find(now, &place.target, &place.name))
}

fn find(now: &[Place], at: &Target, name: &Name) -> Option<Target> {
    now.iter().find(|place| if name.is_some() { place.name == *name } else { place.target == *at }).map(|place| place.target.clone())
}

/// What leads into a panel, for the way back out.
fn way_into(panel: Panel, apps: bool) -> Option<Target> {
    Some(match panel {
        Panel::Wifi => Target::WifiText,
        Panel::Bluetooth => Target::BluetoothText,
        Panel::Sound => Target::Output,
        Panel::Battery => Target::Battery,
        Panel::Session => Target::Power,
        Panel::Displays => Target::Display,
        Panel::Capture => Target::Toggle(Toggle::Capture),
        Panel::Alerts => Target::Destination(Destination::Alerts),
        Panel::Calendar if apps => Target::Date,
        Panel::Calendar => Target::Destination(Destination::Calendar),
        Panel::Windows => Target::Destination(Destination::Windows),
        Panel::Map => Target::Destination(Destination::Map),
        Panel::Overview | Panel::AgentAsk | Panel::AgentPlan | Panel::AgentRun => return None,
    })
}

impl Shell {
    /// The card takes the keys from the app under it, until it closes.
    pub fn take_keys(&mut self) {
        if self.orb_expanded() && !self.card.keys.has {
            self.card.keys = CardKeys { has: true, ..Default::default() };
            self.come_over();
        }
    }

    pub fn panel_has_keys(&self) -> bool {
        self.orb_expanded() && self.card.keys.has
    }

    pub(crate) fn keys_at(&self) -> Option<&Target> {
        self.card.keys.at.as_ref().filter(|_| self.panel_has_keys())
    }

    /// The panel on top is drawn, so there is something to walk through.
    fn keys_ready(&self) -> bool {
        self.card.keys.panel == Some((self.card.top(), self.card.depth())) && self.card.shown == self.card.top()
    }

    /// The keys go on from `target`, which may only be there once the panel is drawn again.
    pub(crate) fn jump_to(&mut self, target: Target) {
        let keys = &mut self.card.keys;
        if keys.has && !matches!(target, Target::Surface | Target::ScrollBar) {
            (keys.at, keys.name, keys.jumped) = (Some(target), None, true);
        }
    }

    pub(crate) fn forget_waiting_keys(&mut self) {
        self.card.keys.waiting.clear();
    }

    /// A field that is typed in has the keys' ring, and not its own.
    pub(crate) fn ringed(&self, target: &Target) -> bool {
        self.keys_at() == Some(target)
    }

    fn keys_stops(&self) -> Vec<Stop<Target>> {
        let mut stops = self.card.hits.stops();
        stops.retain(|stop| !matches!(stop.target, Target::Surface | Target::ScrollBar));
        stops
    }

    fn known_as(&self, target: &Target) -> Name {
        match target {
            Target::Bluetooth(i) => self.card.bt_drawn.get(i).cloned(),
            Target::AlertBody(i) | Target::AlertStack(i) => self.alert_name(*i),
            Target::AlertAction(i, action) => self.alert_name(*i).map(|name| format!("{name}{OF_ALERT}{action}")),
            Target::SoundOutput(i) => self.sound_output_name(*i),
            Target::Slider(Slider::App(i)) => self.sound_app_name(*i).map(|app| format!("volume of {app}")),
            Target::PrivacyApp(i) | Target::PrivacyStop(i) => self.privacy_shown().get(*i).map(|row| {
                let stops = matches!(target, Target::PrivacyStop(_));
                format!("{} {}{}", row.app, row.does, if stops { ", stop" } else { "" })
            }),
            Target::DisplaySlab(i) => self.display_name(*i),
            _ => None,
        }
    }

    /// Where the keys begin in a panel: below its title, whose row can switch things off or clear them all.
    fn first_of(&self, now: &[Place]) -> Option<Target> {
        let first = |fits: &dyn Fn(&Target) -> bool| now.iter().map(|place| &place.target).find(|target| fits(target)).cloned();
        let named = match self.card.top() {
            Panel::Overview => Some(Target::Destination(Destination::Alerts)),
            Panel::Capture => Some(self.capture_first()),
            Panel::AgentAsk => Some(Target::AskField),
            _ => None,
        };
        let head = |target: &Target| matches!(target, Target::Back | Target::HeadSwitch | Target::HeadAction | Target::WifiSwitch);
        let named = named.and_then(|wanted| first(&|target| *target == wanted));
        named.or_else(|| first(&|target| !head(target))).or_else(|| first(&|target| *target != Target::Back)).or_else(|| first(&|_| true))
    }

    /// What took the place of something that is gone, if that isn't what stood beside it.
    fn instead_of(&self, gone: &Target, name: &Name) -> Option<Target> {
        match gone {
            // Stacked, or no longer, it is still that alert.
            Target::AlertBody(_) | Target::AlertStack(_) | Target::AlertAction(..) => self.alert_called(name.as_deref()?.split(OF_ALERT).next()?),
            Target::SessionRow(action) if self.demo.confirm == Some(*action) => Some(Target::SessionCancel),
            Target::Network(ssid) if self.control.current.as_ref().is_some_and(|net| net.ssid == *ssid) => Some(Target::Disconnect),
            _ => None,
        }
    }

    /// After the panel is drawn: what the keys are on now, in sight, with its ring. `passes` are the parts it was
    /// drawn in, the one that scrolls last.
    pub(crate) fn settle_keys(&mut self, c: &mut Canvas, passes: &[Pass], top: f32) {
        let stops = self.keys_stops();
        if !self.panel_has_keys() || self.card.shown != self.card.top() || stops.is_empty() {
            return;
        }
        let from_top = |stop: &Stop<Target>| {
            let top = passes.iter().find(|pass| Some(pass.sight) == stop.sight).map_or(top, |pass| pass.top);
            [stop.rect[0], stop.rect[1] - top, stop.rect[2], stop.rect[3]]
        };
        let now: Vec<Place> =
            stops.iter().map(|stop| Place { target: stop.target.clone(), name: self.known_as(&stop.target), rect: from_top(stop) }).collect();
        let panel = (self.card.top(), self.card.depth());
        let is_new = self.card.keys.panel != Some(panel);
        let back_on = if is_new { self.follow_trail(panel) } else { None };
        let there = |target: Target| now.iter().any(|place| place.target == target).then_some(target);

        let typing = self.hud_input_focused().then(|| [Target::Password, Target::AskField].into_iter().find_map(there)).flatten();
        let keys = &self.card.keys;
        let stays = keys.at.as_ref().filter(|_| !is_new || keys.jumped).and_then(|at| {
            let instead = || self.instead_of(at, &keys.name).and_then(there);
            find(&now, at, &keys.name).or_else(instead).or_else(|| beside(&keys.order, at, &keys.name, &now))
        });
        let Some(at) = typing.or(stays).or(back_on.and_then(there)).or_else(|| self.first_of(&now)) else { return };
        let Some(stop) = stops.iter().find(|stop| stop.target == at) else { return };

        let moved = is_new || self.card.keys.at.as_ref() != Some(&at);
        let name = self.known_as(&at);
        let keys = &mut self.card.keys;
        if is_new {
            (keys.ring, keys.slides) = (None, None);
        }
        (keys.at, keys.name, keys.order, keys.panel, keys.jumped) = (Some(at.clone()), name, now, Some(panel), false);
        keys.place = Some(stop.ring.0);
        if moved {
            self.type_where_the_keys_are();
        }
        // An open row is wanted whole, and its panel has said so.
        let is_open = matches!(&at, Target::Network(ssid) if self.card.wifi.expanded.as_ref() == Some(ssid));
        let scrolls = passes.last().is_some_and(|pass| stop.sight == Some(pass.sight));
        if scrolls && !is_open && self.asks().as_ref() == Some(&at) {
            self.card.scroll.wants(at, stop.rect);
        }
        self.draw_ring(c, stop.ring.0, stop.ring.1, stop.sight);
    }

    /// Another panel is there: remembers what led to it, or says what led away from it.
    fn follow_trail(&mut self, (_, depth): (Panel, usize)) -> Option<Target> {
        let apps = self.drawer.has_apps();
        let keys = &mut self.card.keys;
        let (was, before) = keys.panel?;
        if depth > before {
            keys.trail.extend(keys.order.iter().map(|place| &place.target).find(|target| keys.at.as_ref() == Some(target)).map(|at| (before, at.clone())));
            return None;
        }
        let led = keys.trail.iter().position(|(at, _)| *at == depth).map(|i| keys.trail.drain(i..).next());
        led.flatten().map(|(_, target)| target).or_else(|| way_into(was, apps))
    }

    fn draw_ring(&mut self, c: &mut Canvas, rect: Rect, radius: f32, sight: Option<Rect>) {
        let still = self.theme.still || self.theme.fades;
        let keys = &mut self.card.keys;
        let shown = match keys.slides.filter(|_| !still) {
            Some((from, age)) => {
                let left = (1.0 - age / SLIDE_MS).clamp(0.0, 1.0).powi(3);
                std::array::from_fn(|i| rect[i] + (from[i] - rect[i]) * left)
            }
            None => rect,
        };
        keys.ring = Some(shown);
        c.layer();
        if let Some(sight) = sight {
            c.begin_clip(sight);
        }
        widgets::focus_ring(c, shown, radius);
        if sight.is_some() {
            c.end_clip();
        }
    }

    /// True: the ring is on its way, or keys wait for a panel.
    pub(crate) fn tick_keys(&mut self, dt_ms: f32) -> bool {
        if !self.panel_has_keys() {
            return false;
        }
        if self.keys_ready() {
            for key in std::mem::take(&mut self.card.keys.waiting) {
                self.panel_key(key);
            }
        }
        let keys = &mut self.card.keys;
        if let Some((_, age)) = keys.slides.as_mut() {
            *age += dt_ms;
        }
        keys.slides.take_if(|(_, age)| *age >= SLIDE_MS);
        keys.slides.is_some() || !keys.waiting.is_empty()
    }

    /// A key while the control centre has them.
    pub fn panel_key(&mut self, key: PanelKey) {
        if !self.panel_has_keys() {
            return;
        }
        let keys = &mut self.card.keys;
        let Some(at) = keys.at.clone().filter(|at| !keys.jumped && keys.order.iter().any(|place| place.target == *at)).filter(|_| self.keys_ready()) else {
            let waiting = &mut self.card.keys.waiting;
            if waiting.len() < WAITING {
                waiting.push(key);
            }
            return;
        };
        if self.held_display_key(key) {
            return;
        }
        let way = if key == PanelKey::Left { -1 } else { 1 };
        match (key, &at) {
            (PanelKey::Press, _) => self.press_by_key(at),
            (PanelKey::Left | PanelKey::Right, Target::Slider(slider)) => self.step_slider(*slider, way > 0),
            (PanelKey::Left | PanelKey::Right, Target::MapWell) => self.card.map_pose.yaw += TURN * way as f32,
            (PanelKey::Left | PanelKey::Right, Target::CalendarDay(day)) => {
                if let Some(day) = self.day_beside(*day, way) {
                    self.walk_to(Target::CalendarDay(day));
                }
            }
            (PanelKey::Delete, Target::AlertBody(i) | Target::AlertStack(i) | Target::AlertAction(i, _)) => self.clear_alert(*i),
            (PanelKey::Menu, Target::Tray(id)) => self.ask(Request::TrayPressed { id: id.clone(), menu: true }),
            (PanelKey::Delete | PanelKey::Menu, _) => {}
            _ => self.walk(key, &at),
        }
    }

    fn walk(&mut self, key: PanelKey, at: &Target) {
        // For Tab the days of a month are one stop: the arrows walk in them.
        let (day, on_a_day) = (self.calendar_day_at(), matches!(at, Target::CalendarDay(_)));
        let tab = matches!(key, PanelKey::Next | PanelKey::Previous);
        let in_the_way = |target: &Target| tab && matches!(target, Target::CalendarDay(other) if *other != day);
        let order = &self.card.keys.order;
        let stops: Vec<(Target, Rect)> = order.iter().filter(|place| !in_the_way(&place.target)).map(|place| (place.target.clone(), place.rect)).collect();
        let Some(to) = led_to(&stops, at, &self.keys_prefer(), key) else { return };
        let onto_days = matches!(to, Target::CalendarDay(_)) && !on_a_day;
        self.walk_to(if onto_days { Target::CalendarDay(day) } else { to });
    }

    fn walk_to(&mut self, to: Target) {
        if let (Target::CalendarDay(day), Some(Target::CalendarDay(_))) = (&to, &self.card.keys.at) {
            self.card.calendar_day = Some(*day);
        }
        let keys = &mut self.card.keys;
        keys.slides = keys.ring.map(|ring| (ring, 0.0));
        keys.name = keys.order.iter().find(|place| place.target == to).and_then(|place| place.name.clone());
        keys.at = Some(to);
        self.type_where_the_keys_are();
    }

    /// Letters go to the field the keys are on, and to none when they are elsewhere.
    fn type_where_the_keys_are(&mut self) {
        let at = self.card.keys.at.as_ref();
        self.card.wifi.input_focused = at == Some(&Target::Password);
        self.card.ask.focused = at == Some(&Target::AskField);
    }

    /// What is chosen in a row of several.
    fn keys_prefer(&self) -> Vec<Target> {
        match self.card.top() {
            Panel::Capture => self.capture_chosen(),
            Panel::Displays => self.displays_chosen(),
            Panel::Battery => self.power_modes().and_then(|(chosen, _)| chosen).map(Target::PowerMode).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    fn step_slider(&mut self, slider: Slider, up: bool) {
        match slider {
            Slider::Volume if !self.sampled => self.ask(Request::StepVolume(up)),
            _ => self.slider_scroll(slider, if up { 1.0 } else { -1.0 }),
        }
    }

    fn press_by_key(&mut self, at: Target) {
        match at.clone() {
            Target::Slider(_) | Target::MapWell => {}
            Target::Back => drop(self.card.back()),
            Target::WifiText => self.card_push(Panel::Wifi),
            Target::DisplaySlab(_) | Target::DisplayDot => self.pick_up_display(&at),
            Target::Tray(id) => self.ask(Request::TrayPressed { id, menu: false }),
            Target::SessionCancel => {
                let about = self.demo.confirm;
                self.card_activate_panel(at);
                if let Some(action) = about {
                    self.jump_to(Target::SessionRow(action));
                }
            }
            // Enter twice takes it.
            Target::CaptureTarget(_) => {
                self.card_activate_panel(at);
                self.jump_to(Target::CapturePrimary);
            }
            _ => self.card_activate_panel(at),
        }
    }

    pub(crate) fn keys_report(&self) -> serde_json::Value {
        let keys = &self.card.keys;
        if !self.panel_has_keys() {
            return serde_json::json!({ "has": false });
        }
        let name = |target: &Target| format!("{target:?}");
        serde_json::json!({
            "has": true,
            "at": keys.at.as_ref().filter(|_| self.keys_ready()).map(name),
            "name": keys.name,
            "ring": keys.ring,
            "place": keys.place,
            "moves": keys.slides.is_some() || self.card.scroll.moves(),
            "waiting": keys.waiting.len(),
            "stops": self.keys_stops().iter().map(|stop| serde_json::json!({ "is": name(&stop.target), "rect": stop.rect })).collect::<Vec<_>>(),
        })
    }

    /// Where the thing is that the keys are on.
    pub(crate) fn keys_place(&self) -> Option<Rect> {
        self.card.keys.place.filter(|_| self.panel_has_keys())
    }
}

#[cfg(test)]
#[path = "tests/keys.rs"]
pub(crate) mod tests;
