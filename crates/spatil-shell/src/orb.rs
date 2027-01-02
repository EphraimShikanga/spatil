//! The orb: its clock, its corners, and the press that opens, talks or drags.

use crate::geom::{Point, Rect};
use spatil_config::Corner;
use spatil_hud::motion::{Eased, spring_step};
use spatil_config::SecondHand;

use crate::frame::OrbFrame;
use crate::{Next, Shell};
use crate::system::Request;
use spatil_hud::orb::{FACE, flight_pose};

impl OrbRuntime {
    /// The card's eased openness.
    pub fn open_value(&self) -> f32 {
        self.open.value
    }

    pub(crate) fn hovered(&self) -> bool {
        self.hovered
    }

    /// On its way to its corner after a drag.
    pub(crate) fn settling(&self) -> bool {
        self.pos.is_some()
    }
}

const TAU: f32 = std::f32::consts::TAU;
const TAP_SLOP: f64 = 6.0;
const SETTLED: f32 = 0.5;


const HOLD_MS: f32 = 300.0;
/// The seconds of a day are only this exact, so a hand looks a little after the moment it moves at.
const CLOCK_ERROR_MS: f32 = 20.0;

/// What a press on the orb has turned out to be so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Pending,
    Hold,
    Drag,
}

impl Press {
    /// Hold and Drag latch: once talking, moving never drags, and a drag never starts talking.
    pub fn advance(self, held_ms: f32, travelled: f64, can_talk: bool) -> Press {
        match self {
            Press::Pending if travelled > TAP_SLOP => Press::Drag,
            Press::Pending if held_ms >= HOLD_MS && can_talk => Press::Hold,
            other => other,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Press::Pending => "pending",
            Press::Hold => "hold",
            Press::Drag => "drag",
        }
    }
}

/// What the pointer is over after a motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hover {
    /// On the orb, the card, a banner or the crown, which take the pointer from the world.
    pub on_orb: bool,
    /// Over any of it, or Level's strip, a module or an open menu.
    pub over_hud: bool,
}

struct OrbDrag {
    grab: (f32, f32),
    press_at: Point,
    since_ms: f64,
    press: Press,
}

struct TalkKey {
    keycode: u32,
    since_ms: f64,
    held: bool,
}

#[derive(Default)]
pub struct OrbRuntime {
    open: Eased,
    hover: Eased,
    ambient: Eased,
    expanded: bool,
    hovered: bool,
    corner: Option<Corner>,
    drag: Option<OrbDrag>,
    pos: Option<(f32, f32)>,
    pos_velocity: (f32, f32),
    frozen_clock: Option<f32>,
    talk_key: Option<TalkKey>,
    kept: Eased,
}

fn corner_rect(
    zone: Rect,
    corner: Corner,
    size: f32,
    margin: f32,
) -> Option<Rect> {
    if zone.w <= 0 || zone.h <= 0 {
        return None;
    }
    let size = size.round().max(1.0) as i32;
    let margin = margin.round().max(0.0) as i32;
    if size + margin * 2 > zone.w || size + margin * 2 > zone.h {
        return None;
    }

    let (left, top) = (zone.x + margin, zone.y + margin);
    let right = zone.x + zone.w - margin - size;
    let bottom = zone.y + zone.h - margin - size;
    let loc = match corner {
        Corner::TopLeft => (left, top),
        Corner::TopRight => (right, top),
        Corner::BottomLeft => (left, bottom),
        Corner::BottomRight => (right, bottom),
    };
    Some(Rect::new(loc.0, loc.1, size, size))
}

/// The face's own square inside the orb's box: where the card morphs from.
pub fn face_rect(orb: [f32; 4]) -> [f32; 4] {
    let inset = orb[2] * 0.5 * (1.0 - FACE);
    [orb[0] + inset, orb[1] + inset, orb[2] - 2.0 * inset, orb[3] - 2.0 * inset]
}

fn nearest_corner(centre: (f32, f32), zone: Rect) -> Corner {
    let mid_x = zone.x as f32 + zone.w as f32 * 0.5;
    let mid_y = zone.y as f32 + zone.h as f32 * 0.5;
    match (centre.0 < mid_x, centre.1 < mid_y) {
        (true, true) => Corner::TopLeft,
        (false, true) => Corner::TopRight,
        (true, false) => Corner::BottomLeft,
        (false, false) => Corner::BottomRight,
    }
}

fn clamp_orb(pos: (f32, f32), size: f32, zone: Rect) -> (f32, f32) {
    let max_x = (zone.x + zone.w) as f32 - size;
    let max_y = (zone.y + zone.h) as f32 - size;
    (
        pos.0.clamp(zone.x as f32, max_x.max(zone.x as f32)),
        pos.1.clamp(zone.y as f32, max_y.max(zone.y as f32)),
    )
}

impl Shell {
    pub fn tick_orb(&mut self, dt_ms: f32) -> Next {
        let mut next = self.tick_drawer(dt_ms / 1000.0).or(self.tick_password(dt_ms / 1000.0)).or(self.tick_closing(dt_ms)).or(self.tick_timer());
        if !self.orb_may_show() || self.away() {
            if self.orb.expanded {
                self.close_orb();
            }
            self.clear_orb();
            return next;
        }
        let params = &self.params;

        // Kept awake (the toggle or a counting inhibitor) holds off Spatil's own idle.
        // Locked, the idle flight would hide the real cursor over the locker.
        let may_idle = !self.kept_awake() && !self.locked && !self.orb_taken();
        let idle = may_idle && self.idle_for_ms >= params.idle_ms;
        if may_idle && !idle {
            next = next.or(self.after(f64::from(params.idle_ms - self.idle_for_ms)));
        }
        let (stiffness, damping) = (
            self.theme.stiffness,
            self.theme.damping,
        );
        let dt = dt_ms / 1000.0;

        let (hovered, expanded) = (self.orb.hovered, self.orb.expanded);
        let mut moves = self.orb.hover.tick(hovered as u8 as f32, stiffness, damping, dt);
        moves |= self.orb.open.tick(expanded as u8 as f32, stiffness, damping, dt);
        let busy = self.agent.phase() != crate::agent::AgentPhase::Idle;
        let ambient_target = (idle && !hovered && !expanded && !busy && self.orb_whole()) as u8 as f32;
        moves |= self.orb.ambient.tick(ambient_target, stiffness, damping, dt);
        // The rim is the closed orb's; the card's Foot orb has none.
        moves |= self.orb.kept.tick((self.kept_awake() && !expanded) as u8 as f32, stiffness, damping, dt);
        let mut look = self.agent.tick(dt_ms, stiffness, damping);
        moves |= self.agent.moves();
        next = next.or(self.tick_banner(dt_ms));
        let open = self.orb.open.value.clamp(0.0, 1.0);
        next = next.or(self.tick_card(dt_ms, open)).or(self.tick_crown(dt_ms)).or(self.tick_level(dt_ms));
        let level = self.level_look(&mut look);

        next = next.or(self.advance_holds());
        self.settle_orb(dt);
        moves |= self.orb.settling() && self.orb.drag.is_none();
        moves |= self.tick_tuck(dt);
        next = next.or(Next::moving(moves));
        let Some(rect) = self.orb_rect() else {
            self.clear_orb();
            return next;
        };

        let ambient = self.orb.ambient.value.clamp(0.0, 1.0);
        let (secs, turns) = self.clock(ambient > 0.0);
        next = next.or(turns);
        let home = self.tucked(rect);
        let drawn = match self.password.flown() {
            true => self.pose_password(home),
            false => self.pose_drawer(home),
        };
        let half = drawn.rect[2] * 0.5;
        let flight = flight_pose(
            ambient,
            (self.pointer.x as f32, self.pointer.y as f32),
            (drawn.rect[0] + half, drawn.rect[1] + half),
            half * FACE,
            TAU * (secs / 60.0).fract(),
        );

        self.frame = Some(OrbFrame {
            rect: drawn.rect,
            small: [drawn.opacity, drawn.minor, drawn.stroke],
            seconds_of_day: secs,
            open: self.orb.open.value.clamp(0.0, 1.0),
            hover: self.orb.hover.value.clamp(0.0, 1.0),
            dial: if self.params.digits { 0.0 } else { 1.0 },
            ambient,
            hand: flight.hand,
            card: face_rect(drawn.rect),
            card_radius: half * FACE,
            blend: 0.0,
            warn: 0.0,
            warn_color: self.params.palette.amber,
            facing: self.orb_corner().facing(),
            agent: look,
            crown: Default::default(),
            level,
            surface_alpha: 1.0,
            shadow: [0.0; 3],
            band: Default::default(),
            kept: self.orb.kept.value.clamp(0.0, 1.0),
            leaves: self.closing.orb_look(),
        });

        self.flight = flight.hide_real_cursor.then_some(flight);
        next
    }

    /// The time the hands show, and when they are next somewhere else.
    fn clock(&self, seconds_show: bool) -> (f32, Next) {
        if let Some(frozen) = self.orb.frozen_clock {
            return (frozen, Next::Rest);
        }
        let now = self.seconds_of_day;
        let ticks = self.params.second_hand == SecondHand::Ticks || self.theme.still || self.theme.fades;
        let every = |seconds: f32| self.after(f64::from((seconds - now % seconds) * 1000.0 + CLOCK_ERROR_MS));
        match seconds_show {
            false => (now, every(60.0)),
            true if ticks => (now.floor(), every(1.0)),
            true => (now, Next::Now),
        }
    }

    /// A still pointer sends no motion, so a hold is noticed here rather than in the input path.
    fn advance_holds(&mut self) -> Next {
        use crate::agent::AgentEvent;
        let can_talk = self.agent.phase().can_talk();
        let now = self.now_ms;
        if let Some(drag) = self.orb.drag.as_mut() {
            let held_ms = (now - drag.since_ms) as f32;
            let before = drag.press;
            drag.press = before.advance(held_ms, 0.0, can_talk);
            if before == Press::Pending && drag.press == Press::Hold {
                self.agent.apply(AgentEvent::Hold);
            }
        }
        if let Some(key) = self.orb.talk_key.as_mut()
            && !key.held
            && (now - key.since_ms) as f32 >= HOLD_MS
            && can_talk
        {
            key.held = true;
            self.agent.apply(AgentEvent::Hold);
        }
        let presses = self.orb.drag.as_ref().filter(|drag| drag.press == Press::Pending).map(|drag| drag.since_ms);
        let keys = self.orb.talk_key.as_ref().filter(|key| !key.held).map(|key| key.since_ms);
        let holds = |since: Option<f64>| Next::at(since.map(|since| since + f64::from(HOLD_MS)).filter(|at| *at > now));
        holds(presses).or(holds(keys))
    }

    pub fn talk_key_down(&mut self, keycode: u32) {
        self.orb.talk_key = Some(TalkKey { keycode, since_ms: self.now_ms, held: false });
    }

    pub fn is_talk_key(&self, keycode: u32) -> bool {
        self.orb.talk_key.as_ref().is_some_and(|k| k.keycode == keycode)
    }

    pub fn talk_key_up(&mut self) {
        let Some(key) = self.orb.talk_key.take() else {
            return;
        };
        if key.held {
            self.agent.apply(crate::agent::AgentEvent::Release);
        } else {
            self.open_typing("");
        }
    }

    /// Esc while listening: nothing is sent, and the press or key still held is spent.
    pub fn cancel_listening(&mut self) -> bool {
        if !self.agent.apply(crate::agent::AgentEvent::Cancel) {
            return false;
        }
        self.orb.drag = None;
        self.orb.talk_key = None;
        true
    }

    fn settle_orb(&mut self, dt: f32) {
        if self.orb.drag.is_some() {
            return;
        }
        let (Some(pos), Some(resting)) = (self.orb.pos, self.orb_resting_rect()) else {
            return;
        };
        let target = (resting.x as f32, resting.y as f32);
        let (stiffness, damping) = (
            self.theme.stiffness,
            self.theme.damping,
        );
        let (x, vx) = spring_step(pos.0, self.orb.pos_velocity.0, target.0, stiffness, damping, dt);
        let (y, vy) = spring_step(pos.1, self.orb.pos_velocity.1, target.1, stiffness, damping, dt);

        let settled = (x - target.0).abs() < SETTLED
            && (y - target.1).abs() < SETTLED
            && vx.abs() < SETTLED * 10.0
            && vy.abs() < SETTLED * 10.0;
        if settled {
            self.orb.pos = None;
            self.orb.pos_velocity = (0.0, 0.0);
        } else {
            self.orb.pos = Some((x, y));
            self.orb.pos_velocity = (vx, vy);
        }
    }

    /// Puts the orb at `pos` (its box's corner), from where it springs to rest.
    pub fn place_orb(&mut self, pos: (f32, f32)) {
        self.orb.pos = Some(pos);
        self.orb.pos_velocity = (0.0, 0.0);
    }

    fn clear_orb(&mut self) {
        self.frame = None;
        self.flight = None;
    }

    pub fn orb_corner(&self) -> Corner {
        self.orb.corner.unwrap_or(self.params.corner)
    }

    /// The orb as it is without its card, a banner or anything else it says.
    pub fn orb_alone(&self) -> (Option<OrbFrame>, Vec<spatil_hud::render::text::TextRun>) {
        let alone = self.frame.as_ref().map(|frame| {
            let mut crown = frame.crown.clone();
            crown.strip_style[0] = 0.0;
            OrbFrame {
                open: 0.0,
                hover: 0.0,
                card: face_rect(frame.rect),
                card_radius: frame.rect[2] * 0.5 * FACE,
                blend: 0.0,
                level: Default::default(),
                crown,
                surface_alpha: 1.0,
                shadow: [0.0; 3],
                band: Default::default(),
                ..frame.clone()
            }
        });
        (alone, self.clock_digits().into_iter().collect())
    }

    /// One that is turned off still brings the question for a password.
    fn orb_may_show(&self) -> bool {
        self.params.enabled || self.password.out()
    }

    fn orb_resting_rect(&self) -> Option<Rect> {
        if self.away() || !self.orb_may_show() {
            return None;
        }
        corner_rect(self.zone, self.orb_corner(), self.params.size, self.params.margin)
    }

    /// Where the orb would be, also while it is off or away.
    pub fn orb_place(&self) -> Option<Rect> {
        self.orb_rect().or_else(|| corner_rect(self.zone, self.orb_corner(), self.params.size, self.params.margin))
    }

    /// The whole orb's box, also while it is small: what hangs off the orb hangs off this.
    pub fn orb_rect(&self) -> Option<Rect> {
        let resting = self.orb_resting_rect()?;
        let Some(pos) = self.orb.pos else {
            return Some(resting);
        };
        Some(Rect { x: pos.0.round() as i32, y: pos.1.round() as i32, ..resting })
    }

    pub fn set_orb_corner(&mut self, corner: Corner) {
        if self.orb_corner() == corner && self.orb.corner.is_some() {
            return;
        }
        self.orb.corner = Some(corner);
        self.ask(Request::SaveCorner(corner));
        tracing::info!("the orb moved to {}", corner.as_str());
    }

    /// Places the orb for this session only, without touching the saved corner.
    pub fn preview_orb_corner(&mut self, corner: Corner) {
        self.orb.corner = Some(corner);
    }

    /// Back to the configured corner; false if it was there already.
    pub fn unpin_orb_corner(&mut self) -> bool {
        self.orb.corner.take().is_some()
    }

    /// The orb takes a click at `point`: never while it is small, when its corner is the window's.
    pub fn orb_contains(&self, point: Point) -> bool {
        if !self.orb_whole() {
            return false;
        }
        let Some(rect) = self.orb_rect() else {
            return false;
        };
        let radius = rect.w as f64 * 0.5;
        let cx = rect.x as f64 + radius;
        let cy = rect.y as f64 + radius;
        let (dx, dy) = (point.x - cx, point.y - cy);
        dx * dx + dy * dy <= radius * radius
    }

    /// The time every face shows.
    pub(crate) fn time_shown(&self) -> f32 {
        self.orb.frozen_clock.unwrap_or(self.seconds_of_day)
    }

    /// Stops the clock at `secs` past midnight, so snapshots are repeatable.
    pub fn freeze_orb_clock(&mut self, secs: f32) {
        self.orb.frozen_clock = Some(secs);
    }

    pub fn orb_expanded(&self) -> bool {
        self.orb.expanded
    }

    pub fn open_orb(&mut self) {
        self.close_over();
        self.stay_away();
        self.card.keys.let_go();
        self.orb.expanded = true;
        self.ask(Request::CardOpened);
    }

    pub fn close_orb(&mut self) {
        if self.panel_has_keys() {
            self.leave_again();
        }
        self.card.keys.let_go();
        self.orb.expanded = false;
        self.card.power_opened = false;
    }

    /// The pointer moved, with or without a button held.
    pub fn pointer_hover(&mut self, point: Point) -> Hover {
        if self.menu_is_open() {
            self.menu_hover(point);
        }
        if self.password.is_open() {
            self.password_motion(point);
            self.orb.hovered = false;
            self.set_hovered_module(None);
            return Hover { on_orb: true, over_hud: true };
        }
        if self.closing.is_open() {
            self.closing_motion(point);
            self.orb.hovered = false;
            self.set_hovered_module(None);
            return Hover { on_orb: false, over_hud: self.closing_contains(point) };
        }
        if self.drawer.is_open() {
            if !self.menu_is_open() {
                self.drawer_motion(point);
            }
            self.orb.hovered = false;
            self.set_hovered_module(None);
            return Hover { on_orb: true, over_hud: true };
        }
        let module = self.module_at(point);
        let on_orb = self.orb_contains(point)
            || self.card_contains(point)
            || self.banner_contains(point)
            || self.crown_contains(point)
            || self.orb_dragging();
        self.crown_hover(point);
        self.orb.hovered = on_orb;
        self.card_hover(point);
        let over_hud =
            on_orb || self.level_contains(point) || module.is_some() || (self.menu_is_open() && self.menu_contains(point));
        // No hover tooltips on card items.
        let in_card = self.card_contains(point);
        let orb_tip = self.orb_contains(point) && !self.signs().is_empty();
        let tray_tip = module.filter(|id| matches!(id, crate::module::ModuleId::Tray(_)) && !in_card);
        self.set_hovered_module(if orb_tip { Some(crate::module::ModuleId::Orb) } else { tray_tip });
        Hover { on_orb, over_hud }
    }

    /// Anything of the shell's is at `point`.
    pub fn hud_at(&self, point: Point) -> bool {
        self.menu_is_open()
            || self.drawer.is_open()
            || self.password.is_open()
            || self.closing_contains(point)
            || self.orb_contains(point)
            || self.card_contains(point)
            || self.banner_contains(point)
            || self.crown_contains(point)
            || self.level_contains(point)
            || self.module_at(point).is_some()
    }

    pub fn orb_report(&self) -> serde_json::Value {
        let params = &self.params;
        let rect = self.orb_rect();
        serde_json::json!({
            "enabled": params.enabled,
            "visible": self.frame.is_some(),
            "rect": rect.map(|r| [r.x, r.y, r.w, r.h]),
            "idle_ms": params.idle_ms,
            "idle_for_ms": self.idle_for_ms as u64,
            "corner": self.orb_corner().as_str(),
            "corner_pinned": self.orb.corner.is_some(),
            "dragging": self.orb.drag.as_ref().is_some_and(|d| d.press == Press::Drag),
            "gesture": self.orb.drag.as_ref().map(|d| d.press.as_str()),
            "talk_key_held": self.orb.talk_key.as_ref().map(|k| k.held),
            "settling": self.orb.pos.is_some() && self.orb.drag.is_none(),
            "hovered": self.orb.hovered,
            "expanded": self.orb.expanded,
            "hover": self.orb.hover.value,
            "kept_awake": self.kept_awake(),
            "kept": self.orb.kept.value,
            "kept_tooltip": self.kept_awake_tooltip(),
            "tuck": self.tuck_report(),
            "drawn": self.frame.as_ref().map(|f| f.rect),
            "open": self.orb.open.value,
            "ambient": self.orb.ambient.value,
            "hand": self.frame.as_ref().map_or(0.0, |f| f.hand),
            "cursor_hidden": self.flight.is_some(),
            "cursor_flying": self.flight.is_some_and(|f| f.arrow_alpha > 0.002),
            "seconds_of_day": self.seconds_of_day,
            "agent": self.agent.report(),
            "watching": self.privacy_report(),
            "messages_wait": self.messages_wait,
            "banner": self.banner_report(),
            "crown": self.crown_report(),
            "card": self.card_report(),
            "drawer": self.drawer_report(),
            "password": self.password_report(),
            "closing": self.closing.report(),
            "timer": self.timer.report(),
            "battery": self.battery.report(),
        })
    }

    /// The control centre, the volume, a message and the music strip are where the label would be.
    pub(crate) fn label_has_room(&self) -> bool {
        !(self.orb.expanded || self.level_out() || self.banner.out() || self.crown_out() || self.orb_dragging())
    }

    pub fn orb_press(&mut self, point: Point) -> bool {
        if !self.orb_contains(point) {
            if self.orb.expanded {
                self.close_orb();
            }
            return false;
        }
        let Some(rect) = self.orb_rect() else {
            return false;
        };
        self.orb.drag = Some(OrbDrag {
            grab: (
                rect.x as f32 - point.x as f32,
                rect.y as f32 - point.y as f32,
            ),
            press_at: point,
            since_ms: self.now_ms,
            press: Press::Pending,
        });
        true
    }

    pub fn orb_dragging(&self) -> bool {
        self.orb.drag.is_some()
    }

    pub fn orb_drag_motion(&mut self, point: Point) -> bool {
        let can_talk = self.agent.phase().can_talk();
        let now = self.now_ms;
        let Some(drag) = self.orb.drag.as_mut() else {
            return false;
        };
        let (dx, dy) = (point.x - drag.press_at.x, point.y - drag.press_at.y);
        let held_ms = (now - drag.since_ms) as f32;
        let before = drag.press;
        drag.press = before.advance(held_ms, (dx * dx + dy * dy).sqrt(), can_talk);
        let target = (point.x as f32 + drag.grab.0, point.y as f32 + drag.grab.1);
        match drag.press {
            Press::Drag => {}
            Press::Hold if before == Press::Pending => {
                self.agent.apply(crate::agent::AgentEvent::Hold);
                return true;
            }
            _ => return true,
        }

        let size = self.params.size;
        let zone = self.zone;
        self.orb.expanded = false;
        self.orb.pos = Some(clamp_orb(target, size, zone));
        self.orb.pos_velocity = (0.0, 0.0);
        true
    }

    pub fn orb_release(&mut self) -> bool {
        use crate::agent::{AgentEvent, AgentPhase};
        let Some(drag) = self.orb.drag.take() else {
            return false;
        };
        match drag.press {
            // A release while listening always sends, however the listening began.
            Press::Hold | Press::Pending if self.agent.phase() == AgentPhase::Listening => {
                self.agent.apply(AgentEvent::Release);
            }
            Press::Hold => {}
            Press::Pending if self.orb.expanded => self.close_orb(),
            // Over a fullscreen window the orb is only there with what is over.
            Press::Pending if self.stands_aside => self.close_over(),
            Press::Pending => self.open_orb(),
            Press::Drag => {
                if let Some(pos) = self.orb.pos {
                    let half = self.params.size * 0.5;
                    let centre = (pos.0 + half, pos.1 + half);
                    let corner = nearest_corner(centre, self.zone);
                    self.set_orb_corner(corner);
                }
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "tests/orb.rs"]
mod tests;
