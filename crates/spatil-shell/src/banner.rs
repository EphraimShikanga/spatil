//! The banner that morphs out of the closed orb while the agent listens, thinks, plans, works and answers.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::geom::Point;
use spatil_config::{AGENT_NAME, Corner};
use spatil_hud::motion::{EASE, EASE_OUT, Tween, cubic_bezier};
use spatil_hud::render::HudRenderer;
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::render::text::TextRun;
use spatil_hud::text::REGULAR;
use spatil_hud::tone::{Edge, Look, Tone};
use spatil_hud::widgets::{inside, with_alpha};
use spatil_hud::size::{corner, gap, height, pad, text};

use crate::agent::{AgentEvent, AgentPhase};
use crate::low_battery::Low;
use crate::system::Request;
use crate::{Next, Shell};

const INSET: f32 = 12.0;
const PILL: [f32; 3] = [352.0, 76.0, 38.0];
const ANSWER_W: f32 = 380.0;
/// What was said, and what is being done.
const WORDS: f32 = 13.5;
const PLAN_W: f32 = 380.0;
const PLAN_R: f32 = corner::CARD;
const PLAN_PAD: f32 = 18.0;
const FAR_PAD: f32 = 22.0;
const ORB_PAD: f32 = 84.0;
const ANSWER_ORB_PAD: f32 = 80.0;
const BUTTONS_ORB_PAD: f32 = 66.0;
const APPEAR_DELAY_MS: f32 = 160.0;
const APPEAR_MS: f32 = 260.0;
const APPEAR_RISE: f32 = 4.0;
/// CSS `line-height: normal` for Noto Sans: ascent plus descent, in ems.
const NORMAL: f32 = 1.362;
const MEDIUM: u16 = 500;
const SEMIBOLD: u16 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A notification arriving.
    Alert,
    /// A timer is over.
    TimeUp,
    Battery(Low),
    Listening,
    Thinking,
    Plan,
    Working,
    Answering,
}

impl Kind {
    fn of(phase: AgentPhase) -> Option<Self> {
        Some(match phase {
            AgentPhase::Listening => Self::Listening,
            AgentPhase::Thinking => Self::Thinking,
            AgentPhase::WaitingForYou => Self::Plan,
            AgentPhase::Working { .. } => Self::Working,
            AgentPhase::Answering => Self::Answering,
            AgentPhase::Idle | AgentPhase::Done => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerButton {
    DoIt,
    Change,
    Undo,
    SavePower,
    CloseBattery,
}

impl BannerButton {
    /// What it tells the agent, if it is about the agent.
    fn event(self) -> Option<AgentEvent> {
        Some(match self {
            Self::DoIt => AgentEvent::DoIt,
            Self::Change => AgentEvent::Change,
            Self::Undo => AgentEvent::Undo,
            Self::SavePower | Self::CloseBattery => return None,
        })
    }
}

#[derive(Clone, Default)]
struct PlanText {
    said: Vec<String>,
    steps: Vec<Vec<String>>,
    height: f32,
}

/// The prototype's resting banner: an invisible orb-sized disc at the card's inset.
const HIDDEN: [f32; 3] = [56.0, 56.0, 28.0];
/// `transition: width .42s cubic-bezier(.2,.9,.25,1), height .42s …, border-radius .42s …, opacity .2s`
const MORPH_MS: f32 = 420.0;
const MORPH_CURVE: [f32; 4] = [0.2, 0.9, 0.25, 1.0];
const FADE_MS: f32 = 200.0;
/// A 340x80 pill, radius 40, held for 4s before it folds into the rim dot.
const ALERT: [f32; 3] = [340.0, 80.0, 40.0];
pub const ALERT_HOLD_MS: f32 = 4000.0;

pub struct BannerRuntime {
    opacity: Tween,
    size: [Tween; 3],
    target: [f32; 3],
    shown: Option<Kind>,
    content_ms: f32,
    rect: Option<[f32; 4]>,
    buttons: Vec<(BannerButton, [f32; 4])>,
    plan: Option<(u64, PlanText)>,
    /// The notification on show and how long it has been out.
    pub arrival: Option<(crate::sample::Alert, f32)>,
    /// How long the arrival holds before it folds: 4s, or 10s for a critical notification.
    pub arrival_hold_ms: f32,
    /// It was on show at the last frame.
    arrival_shows: bool,
    held_back: bool,
}

impl Default for BannerRuntime {
    fn default() -> Self {
        Self {
            opacity: Tween::new(0.0, FADE_MS, EASE),
            size: HIDDEN.map(|v| Tween::new(v, MORPH_MS, MORPH_CURVE)),
            target: HIDDEN,
            shown: None,
            content_ms: 0.0,
            rect: None,
            buttons: Vec::new(),
            plan: None,
            arrival: None,
            arrival_hold_ms: ALERT_HOLD_MS,
            arrival_shows: false,
            held_back: false,
        }
    }
}

impl BannerRuntime {
    /// A banner is on show, or still on its way in or out.
    pub fn out(&self) -> bool {
        self.shows() || self.arrival.is_some()
    }

    /// The same, but for a notification that waits.
    pub(crate) fn shows(&self) -> bool {
        self.shown.is_some() || self.opacity.value() > 0.01
    }
}

struct Ink {
    text: [f32; 4],
    label: [f32; 4],
    said: [f32; 4],
    ring: [f32; 4],
    button: [f32; 4],
    on_primary: [f32; 4],
    surface: [f32; 4],
}

impl Ink {
    fn new(body: [f32; 4]) -> Self {
        Self {
            text: Tone::Text.rgba(),
            label: Tone::Quiet.rgba(),
            said: Tone::Soft.rgba(),
            ring: Tone::Hollow.rgba(),
            button: Tone::Key.rgba(),
            on_primary: Tone::DarkInk.rgba(),
            // The orb shader's card surface.
            surface: if Look::worn().more { Tone::Card.rgba() } else { [body[0] * 1.3, body[1] * 1.3, body[2] * 1.3, 1.0] },
        }
    }
}

/// The banner's rect for a size, its near corner `INSET` outside the orb's, as the card's is.
pub fn anchor(corner: Corner, orb: [f32; 4], w: f32, h: f32) -> [f32; 4] {
    let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let x = if right { orb[0] + orb[2] + INSET - w } else { orb[0] - INSET };
    let y = if bottom { orb[1] + orb[3] + INSET - h } else { orb[1] - INSET };
    [x, y, w, h]
}

/// The text column of a pill: `far` from the end away from the orb, `near` from the orb's end.
fn pill_column(corner: Corner, rect: [f32; 4], near: f32) -> (f32, f32) {
    let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let (left_pad, right_pad) = if right { (FAR_PAD, near) } else { (near, FAR_PAD) };
    (rect[0] + left_pad, rect[2] - left_pad - right_pad)
}

/// Where a line of `size` text sits inside a CSS line box of `line` height starting at `top`.
fn line_y(top: f32, line: f32, size: f32) -> f32 {
    top + (line - NORMAL * size) * 0.5
}

fn plan_text(font: &str, said: &str, steps: &[String]) -> PlanText {
    let inner = PLAN_W - PLAN_PAD * 2.0;
    let said = spatil_hud::text::wrap(said, font, text::ROW, REGULAR, inner, usize::MAX);
    let steps: Vec<Vec<String>> = steps
        .iter()
        .map(|s| spatil_hud::text::wrap(s, font, text::ROW, REGULAR, inner - 28.0, usize::MAX))
        .collect();
    let said_h = NORMAL * text::LABEL + 3.0 + said.len().max(1) as f32 * 12.5 * 1.5;
    let steps_h: f32 = steps.iter().map(|l| (l.len().max(1) as f32 * 12.5 * 1.45).max(18.0)).sum::<f32>()
        + 9.0 * steps.len().saturating_sub(1) as f32;
    let mut height = PLAN_PAD + said_h + 14.0 + 36.0 + PLAN_PAD;
    if !steps.is_empty() {
        height += steps_h + 14.0;
    }
    PlanText { said, steps, height }
}

impl Shell {
    fn banner_kind(&self) -> Option<Kind> {
        if self.orb_expanded() || self.card_rect().is_some() || self.banner.held_back || self.orb_taken() {
            return None;
        }
        let arrival = self.banner.arrival.as_ref().filter(|_| !self.stands_aside).map(|_| Kind::Alert);
        Kind::of(self.agent.phase()).or(arrival).or(self.battery_warns().map(Kind::Battery)).or(self.timer_over().map(|_| Kind::TimeUp))
    }

    /// `demo_alert`: the next demo notification arrives. With Focus on nothing
    /// slides out; the dot (a hollow ring under Focus) appears at once.
    pub fn demo_alert(&mut self) {
        let Some(alert) = self.demo.take_arrival() else {
            return;
        };
        crate::sample::log(&format!("notification from {}", alert.app));
        if self.agent.focus {
            self.agent.alerts += 1;
        } else {
            self.banner.arrival = Some((alert, 0.0));
            self.banner.arrival_hold_ms = ALERT_HOLD_MS;
        }
    }

    fn banner_plan(&mut self) -> PlanText {
        let mut hasher = DefaultHasher::new();
        (&self.agent.transcript, &self.agent.plan, &self.theme.font).hash(&mut hasher);
        let key = hasher.finish();
        if let Some((cached, text)) = &self.banner.plan
            && *cached == key
        {
            return text.clone();
        }
        let text = plan_text(&self.theme.font, &self.agent.transcript, &self.agent.plan);
        self.banner.plan = Some((key, text.clone()));
        text
    }

    pub(crate) fn tick_banner(&mut self, dt_ms: f32) -> Next {
        let kind = self.banner_kind();
        let card_open = self.orb_expanded();
        // One that comes behind the open drawer, a question for a password, a fullscreen window or a closing card waits.
        let waits = self.orb_taken() || self.stands_aside || !card_open && self.card_rect().is_some();
        let passed = self.held_for(self.banner.arrival_shows, dt_ms);
        if let Some((alert, ms)) = self.banner.arrival.as_mut().filter(|_| !waits) {
            *ms += passed;
            if *ms >= self.banner.arrival_hold_ms || card_open || self.dimmed {
                // A live notification's dot follows the model (tick_notifications).
                if alert.id == 0 {
                    self.agent.alerts += 1;
                }
                self.banner.arrival = None;
            }
        }
        self.banner.arrival_shows = self.banner.arrival.is_some() && !waits;
        let folds = self.banner.arrival.as_ref().filter(|_| !waits).map(|(_, ms)| self.now_ms + f64::from(self.banner.arrival_hold_ms - ms));
        let kind = if kind == Some(Kind::Alert) && self.banner.arrival.is_none() { None } else { kind };
        let target = match kind {
            Some(Kind::Alert | Kind::TimeUp) => ALERT,
            Some(Kind::Battery(low)) => self.battery_banner(low),
            Some(Kind::Plan) => [PLAN_W, self.banner_plan().height, PLAN_R],
            Some(Kind::Answering) => [ANSWER_W, PILL[1], PILL[2]],
            Some(_) => PILL,
            None => HIDDEN,
        };
        let banner = &mut self.banner;
        banner.target = target;
        banner.opacity.set(kind.is_some() as u8 as f32);
        let mut moves = banner.opacity.tick(dt_ms);
        for (tween, value) in banner.size.iter_mut().zip(target) {
            tween.set(value);
            moves |= tween.tick(dt_ms);
        }
        if banner.shown != kind {
            banner.shown = kind;
            banner.content_ms = 0.0;
        } else {
            banner.content_ms += dt_ms;
        }
        moves |= kind.is_some() && banner.content_ms < APPEAR_DELAY_MS + APPEAR_MS;
        if kind == Some(Kind::TimeUp) {
            self.timer_seen();
        }
        let warns = self.tick_battery(matches!(kind, Some(Kind::Battery(_))), dt_ms);
        Next::moving(moves).or(Next::at(folds)).or(warns)
    }

    /// An agent banner (not a message, a timer or the battery) is out or on its way.
    pub fn voice_banner_out(&self) -> bool {
        !self.banner.held_back && self.banner_kind().is_some_and(|k| !matches!(k, Kind::Alert | Kind::TimeUp | Kind::Battery(_)))
    }

    /// Ends an arrival's hold now: it folds into its rim dot on the next tick.
    pub fn fold_arrival_now(&mut self) {
        if let Some((_, ms)) = self.banner.arrival.as_ref() {
            self.banner.arrival_hold_ms = *ms;
        }
    }

    /// Keeps the agent's banner back, for a fixture frame that shows the dial alone.
    pub fn hold_banner_back(&mut self, held: bool) {
        self.banner.held_back = held;
    }

    pub fn banner_rect(&self) -> Option<[f32; 4]> {
        self.banner.rect
    }

    pub fn banner_contains(&self, point: Point) -> bool {
        self.banner.rect.is_some_and(|rect| inside(rect, point))
    }

    /// A press on the banner: its buttons answer, the rest is swallowed; the orb keeps its own.
    pub fn banner_press(&mut self, point: Point) -> bool {
        if !self.banner_contains(point) || self.orb_contains(point) {
            return false;
        }
        if self.banner.shown == Some(Kind::Alert) {
            match self.banner.arrival.take() {
                Some((alert, _)) if alert.opens => self.ask(Request::AlertOpened(alert.id)),
                _ => self.open_alerts(),
            }
            return true;
        }
        if self.banner.shown == Some(Kind::TimeUp) {
            self.close_timer();
            return true;
        }
        let hit = self.banner.buttons.iter().find(|(_, r)| inside(*r, point)).map(|(b, _)| *b);
        if let Some(Kind::Battery(low)) = self.banner.shown {
            self.press_battery(low, hit);
            return true;
        }
        if let Some(button) = hit
            && button.event().is_some_and(|event| self.agent.apply(event))
            && button == BannerButton::Undo
        {
            self.ask(Request::AgentUndo);
        }
        true
    }

    pub fn banner_button(&self, button: BannerButton) -> Option<[f32; 4]> {
        self.banner.buttons.iter().find(|(b, _)| *b == button).map(|(_, r)| *r)
    }

    pub fn banner_report(&self) -> serde_json::Value {
        serde_json::json!({
            "rect": self.banner.rect,
            "opacity": self.banner.opacity.value(),
            "size": self.banner.size.map(|t| t.value()),
            "buttons": self.banner.buttons.iter().map(|(b, r)| (format!("{b:?}"), *r)).collect::<Vec<_>>(),
        })
    }

    /// Draws the banner surface (through the orb shader's card) and its content into the HUD base layer.
    pub fn draw_banner(&mut self, hud: &mut HudRenderer) {
        self.banner.rect = None;
        self.banner.buttons.clear();
        if self.card_rect().is_some() {
            return;
        }
        let opacity = self.banner.opacity.value();
        let Some(orb) = self.orb_rect() else {
            return;
        };
        if opacity <= 0.002 {
            return;
        }
        let orb = orb.to_f32();
        let corner = self.orb_corner();
        let [w, h, r] = self.banner.size.map(|t| t.value());
        let shape = anchor(corner, orb, w, h);
        if let Some(frame) = self.frame.as_mut() {
            frame.card = shape;
            frame.card_radius = r;
            frame.blend = 96.0 * opacity * (1.0 - opacity);
            frame.surface_alpha = opacity;
            frame.shadow = if matches!(self.banner.shown, Some(Kind::Alert | Kind::TimeUp | Kind::Battery(_))) {
                // CSS `0 18px 44px rgba(0,0,0,0.55)`
                [0.55 * opacity, 18.0, 44.0]
            } else {
                // `box-shadow: 0 22px 54px rgba(0,0,0,0.6)`
                [0.6 * opacity, 22.0, 54.0]
            };
        }
        self.banner.rect = Some(shape);

        let Some(kind) = self.banner.shown else {
            return;
        };
        let [tw, th, _] = self.banner.target;
        let covered = (1.0 - ((w - tw).abs() + (h - th).abs()) / 24.0).clamp(0.0, 1.0);
        let appear = cubic_bezier(EASE_OUT, (self.banner.content_ms - APPEAR_DELAY_MS) / APPEAR_MS);
        let alpha = appear * opacity * covered;
        if alpha <= 0.01 {
            return;
        }
        let rise = APPEAR_RISE * (1.0 - appear);
        let rect = anchor(corner, orb, tw, th);
        if matches!(kind, Kind::Alert | Kind::TimeUp) {
            self.draw_arrival(hud, corner, rect, alpha, rise);
            return;
        }
        if let Kind::Battery(low) = kind {
            let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
            let (far, near) = (20.0, ORB_PAD);
            let x = rect[0] + if right { far } else { near };
            self.banner.buttons = self.draw_battery_banner(hud, low, [x, rect[1] + rise, rect[2] - far - near], alpha);
            return;
        }
        let ink = Ink::new(self.params.body_color);
        let font = self.theme.font.clone();
        let mut panels = std::mem::take(&mut hud.panels);
        let mut runs = std::mem::take(&mut hud.text_runs);
        let mut buttons = Vec::new();
        let paint = Paint { font: &font, alpha };

        match kind {
            Kind::Alert | Kind::TimeUp | Kind::Battery(_) => {}
            Kind::Listening | Kind::Thinking => {
                let listening = kind == Kind::Listening;
                let label = if listening { "Listening · let go to send" } else { "Thinking" };
                let (x, width) = pill_column(corner, rect, ORB_PAD);
                let top = rect[1] + (rect[3] - (NORMAL * text::LABEL + 3.0 + NORMAL * WORDS)) * 0.5 + rise;
                paint.line(&mut runs, label, x, top, text::LABEL, REGULAR, ink.label);
                let caret = if listening { 3.5 } else { 0.0 };
                let (tail, tail_w) =
                    spatil_hud::text::fit_tail(&self.agent.transcript, &font, WORDS, REGULAR, width - caret);
                let text_top = top + NORMAL * text::LABEL + 3.0;
                let text_x = x + width - caret - tail_w;
                let color = if listening { ink.text } else { ink.label };
                paint.line(&mut runs, &tail, text_x, text_top, WORDS, REGULAR, color);
                if listening {
                    let baseline = text_top + 1.069 * WORDS;
                    let caret_rect = [x + width - 1.5, baseline + 2.0 - 15.0, 1.5, 15.0];
                    panels.push(PanelInstance::fill(caret_rect, 0.0, with_alpha(ink.text, alpha)));
                }
            }
            Kind::Working => {
                let (step, total) = match self.agent.phase() {
                    AgentPhase::Working { step, total } => (step, total),
                    _ => (0, 0),
                };
                let n = (step + 1).min(total.max(1));
                let label = format!("Working · step {n} of {}", total.max(1));
                let text = self
                    .agent
                    .plan
                    .get(step.min(total.saturating_sub(1)) as usize)
                    .cloned()
                    .unwrap_or_default();
                let (x, width) = pill_column(corner, rect, ORB_PAD);
                let top = rect[1] + (rect[3] - (NORMAL * text::LABEL + 3.0 + NORMAL * WORDS)) * 0.5 + rise;
                paint.line(&mut runs, &label, x, top, text::LABEL, REGULAR, ink.label);
                let (text, _) = spatil_hud::text::fit(&text, &font, WORDS, REGULAR, width);
                paint.line(&mut runs, &text, x, top + NORMAL * text::LABEL + 3.0, WORDS, REGULAR, ink.text);
            }
            Kind::Answering => {
                let (x, width) = pill_column(corner, rect, ANSWER_ORB_PAD);
                // A request that did nothing has nothing to undo.
                let mut text_w = width;
                if !self.agent.script.steps.is_empty() {
                    let undo_w = spatil_hud::text::measure("Undo", &font, text::SMALL, MEDIUM) + 24.0;
                    let undo = [x + width - undo_w, rect[1] + (rect[3] - 32.0) * 0.5 + rise, undo_w, 32.0];
                    paint.button(&mut panels, &mut runs, undo, corner::BANNER_BUTTON, "Undo", text::SMALL, MEDIUM, ink.button, ink.text);
                    buttons.push((BannerButton::Undo, undo));
                    text_w -= undo_w + 10.0;
                }
                let lines = spatil_hud::text::wrap(&self.agent.answer, &font, text::NORMAL, REGULAR, text_w, 2);
                let line = 13.0 * 1.4;
                let block = NORMAL * text::LABEL + 3.0 + line * lines.len().max(1) as f32;
                let top = rect[1] + (rect[3] - block) * 0.5 + rise;
                paint.line(&mut runs, AGENT_NAME, x, top, text::LABEL, REGULAR, ink.label);
                for (i, l) in lines.iter().enumerate() {
                    let line_top = top + NORMAL * text::LABEL + 3.0 + i as f32 * line;
                    paint.line(&mut runs, l, x, line_y(line_top, line, text::NORMAL), text::NORMAL, REGULAR, ink.text);
                }
            }
            Kind::Plan => {
                let plan = self.banner_plan();
                let rects = plan_layout(corner, rect, &plan, &font);
                paint.line(&mut runs, "You said", rects.said[0], rects.said[1] + rise, text::LABEL, REGULAR, ink.label);
                let said_line = 12.5 * 1.5;
                for (i, l) in plan.said.iter().enumerate() {
                    let top = rects.said[1] + NORMAL * text::LABEL + 3.0 + i as f32 * said_line + rise;
                    paint.line(&mut runs, l, rects.said[0], line_y(top, said_line, text::ROW), text::ROW, REGULAR, ink.said);
                }
                let step_line = 12.5 * 1.45;
                for (i, (lines, at)) in plan.steps.iter().zip(&rects.steps).enumerate() {
                    let circle = [at[0], at[1] + rise, 18.0, 18.0];
                    panels.push(PanelInstance::fill(circle, 9.0, with_alpha(ink.ring, alpha)));
                    let hole = [circle[0] + 1.5, circle[1] + 1.5, 15.0, 15.0];
                    panels.push(PanelInstance::fill(hole, 7.5, with_alpha(ink.surface, alpha)));
                    let n = (i + 1).to_string();
                    let n_w = spatil_hud::text::measure(&n, &font, 10.5, SEMIBOLD);
                    let n_y = line_y(circle[1], 18.0, 10.5);
                    paint.line(&mut runs, &n, circle[0] + (18.0 - n_w) * 0.5, n_y, 10.5, SEMIBOLD, ink.said);
                    for (j, l) in lines.iter().enumerate() {
                        let top = at[1] + j as f32 * step_line + rise;
                        paint.line(&mut runs, l, at[0] + 28.0, line_y(top, step_line, text::ROW), text::ROW, REGULAR, ink.text);
                    }
                }
                let [do_it, change, hint] = rects.buttons;
                let lift = |r: [f32; 4]| [r[0], r[1] + rise, r[2], r[3]];
                paint.button(&mut panels, &mut runs, lift(do_it), corner::PLAN_BUTTON, "Do it", text::ROW, SEMIBOLD, ink.text, ink.on_primary);
                paint.button(&mut panels, &mut runs, lift(change), corner::PLAN_BUTTON, "Change", text::ROW, MEDIUM, ink.button, ink.text);
                let hint_y = line_y(hint[1] + rise, hint[3], text::LABEL);
                paint.line(&mut runs, "or say \"yes\"", hint[0], hint_y, text::LABEL, REGULAR, ink.label);
                buttons.push((BannerButton::DoIt, do_it));
                buttons.push((BannerButton::Change, change));
            }
        }

        hud.panels = panels;
        hud.text_runs = runs;
        self.banner.buttons = buttons;
    }

    /// An arrival's content, and that of a timer that is over: padding 20 at the far end and 84 at the orb's, a 30px chip
    /// with the app's icon, the title and one ellipsised line of the body.
    fn draw_arrival(&mut self, hud: &mut HudRenderer, corner: Corner, rect: [f32; 4], alpha: f32, rise: f32) {
        let alert = match (self.banner.shown, &self.banner.arrival) {
            (Some(Kind::TimeUp), _) => {
                let what = self.timer_over().unwrap_or_default().to_string();
                crate::sample::Alert { icon: "timer", title: "Time is up".to_string(), body: what, ..Default::default() }
            }
            (_, Some((alert, _))) => alert.clone(),
            _ => return,
        };
        let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
        let (pad_far, pad_orb) = (20.0, 84.0);
        let x = rect[0] + if right { pad_far } else { pad_orb };
        let width = rect[2] - pad_far - pad_orb;
        let top = rect[1] + rise;
        let mut c = spatil_hud::canvas::Canvas::new(&self.theme.font, self.hud_log.enabled());
        c.alpha = alpha;
        c.plate("alert.chip", [x, top + 25.0, 30.0, 30.0], corner::BUTTON, Tone::Key);
        match &alert.pixmap {
            Some(key) => c.pixmap("alert.icon", key, [x + 7.0, top + 32.0, 16.0, 16.0]),
            None => c.icon("alert.icon", alert.icon, x + 7.0, top + 32.0),
        }
        let text_x = x + 42.0;
        let text_w = width - 42.0;
        let title = spatil_hud::text::fit(&alert.title, &c.font, text::NORMAL, 500, text_w).0;
        c.text("alert.title", &title, text_x, top + 22.5, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        let body = alert.preview.clone().unwrap_or_else(|| spatil_hud::text::fit(&alert.body, &c.font, text::SMALL, 400, text_w).0);
        c.text("alert.body", &body, text_x, top + 40.5, text::SMALL, 400, 0.0, Tone::Quiet.rgba());
        self.commit_canvas(hud, c);
        if self.hud_log.enabled() {
            self.hud_log.shape("banner", "plate", rect, Some(Tone::Card.rgba()), ALERT[2]);
        }
    }
}

struct PlanRects {
    said: [f32; 2],
    steps: Vec<[f32; 2]>,
    /// Do it, Change, and the "or say yes" hint.
    buttons: [[f32; 4]; 3],
}

/// Sections stack outward from the orb, as the card's do: for a top corner the buttons come first.
fn plan_layout(corner: Corner, rect: [f32; 4], plan: &PlanText, font: &str) -> PlanRects {
    let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let x = rect[0] + PLAN_PAD;
    let said_h = NORMAL * text::LABEL + 3.0 + plan.said.len().max(1) as f32 * 12.5 * 1.5;
    let step_hs: Vec<f32> =
        plan.steps.iter().map(|l| (l.len().max(1) as f32 * 12.5 * 1.45).max(18.0)).collect();
    let steps_h = step_hs.iter().sum::<f32>() + 9.0 * step_hs.len().saturating_sub(1) as f32;

    let mut sections: Vec<(&str, f32)> = vec![("said", said_h)];
    if !plan.steps.is_empty() {
        sections.push(("steps", steps_h));
    }
    sections.push(("buttons", height::BANNER_BUTTON));
    if !bottom {
        sections.reverse();
    }

    let mut y = rect[1] + PLAN_PAD;
    let (mut said, mut steps_top, mut buttons_top) = ([x, y], y, y);
    for (name, h) in sections {
        match name {
            "said" => said = [x, y],
            "steps" => steps_top = y,
            _ => buttons_top = y,
        }
        y += h + 14.0;
    }
    let mut steps = Vec::new();
    let mut sy = steps_top;
    for h in step_hs {
        steps.push([x, sy]);
        sy += h + 9.0;
    }

    let do_w = spatil_hud::text::measure("Do it", font, text::ROW, SEMIBOLD) + 36.0;
    let change_w = spatil_hud::text::measure("Change", font, text::ROW, MEDIUM) + 2.0 * pad::BUTTON;
    let hint_w = spatil_hud::text::measure("or say \"yes\"", font, text::LABEL, REGULAR);
    let row_x = if right { x } else { x + BUTTONS_ORB_PAD };
    let do_it = [row_x, buttons_top, do_w, height::BANNER_BUTTON];
    let change = [row_x + do_w + gap::BUTTONS, buttons_top, change_w, height::BANNER_BUTTON];
    let hint = [change[0] + change_w + gap::BUTTONS, buttons_top, hint_w, height::BANNER_BUTTON];
    PlanRects { said, steps, buttons: [do_it, change, hint] }
}

struct Paint<'a> {
    font: &'a str,
    alpha: f32,
}

impl Paint<'_> {
    #[allow(clippy::too_many_arguments)]
    fn line(&self, runs: &mut Vec<TextRun>, text: &str, x: f32, y: f32, size: f32, weight: u16, color: [f32; 4]) {
        if text.is_empty() {
            return;
        }
        runs.push(TextRun { text: text.to_string(), x, y, size, weight, color: with_alpha(color, self.alpha), tracking: 0.0 });
    }

    #[allow(clippy::too_many_arguments)]
    fn button(
        &self,
        panels: &mut Vec<PanelInstance>,
        runs: &mut Vec<TextRun>,
        rect: [f32; 4],
        radius: f32,
        label: &str,
        size: f32,
        weight: u16,
        fill: [f32; 4],
        text: [f32; 4],
    ) {
        panels.push(PanelInstance::fill(rect, radius, with_alpha(fill, self.alpha)));
        panels.extend(Edge::Plain.round(rect, radius, self.alpha));
        let w = spatil_hud::text::measure(label, self.font, size, weight);
        let y = line_y(rect[1], rect[3], size);
        self.line(runs, label, rect[0] + (rect[2] - w) * 0.5, y, size, weight, text);
    }
}

#[cfg(test)]
impl Shell {
    /// Presses the end away from the orb of the banner as it would be drawn.
    pub(crate) fn press_banner(&mut self) -> bool {
        let orb = self.orb_rect().unwrap_or_default().to_f32();
        let rect = anchor(self.orb_corner(), orb, ALERT[0], ALERT[1]);
        self.banner.rect = Some(rect);
        self.banner_press(Point { x: (rect[0] + 30.0) as f64, y: (rect[1] + rect[3] * 0.5) as f64 })
    }

    pub(crate) fn banner_shows_timer(&self) -> bool {
        self.banner.shown == Some(Kind::TimeUp)
    }
}

#[cfg(test)]
#[path = "tests/banner.rs"]
mod tests;
