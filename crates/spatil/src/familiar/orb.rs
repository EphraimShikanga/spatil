use std::time::{Instant, SystemTime, UNIX_EPOCH};

use smithay::desktop::layer_map_for_output;
use smithay::utils::{Logical, Point, Rectangle};
use spatil_config::{Corner, SessionState};
use spatil_hud::motion::{Eased, spring_step};

use crate::cursor::FlightCursor;
use crate::renderer::orb::{FACE, OrbFrame, SECOND_HAND};
use crate::state::SpatilState;

impl OrbRuntime {
    /// The card's eased openness.
    pub fn open_value(&self) -> f32 {
        self.open.value
    }
}

const TAU: f32 = std::f32::consts::TAU;
const HANDOFF: f32 = 0.72;
const TAP_SLOP: f64 = 6.0;
const SETTLED: f32 = 0.5;

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ramp(v: f32, lo: f32, hi: f32) -> f32 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

const HOLD_MS: f32 = 300.0;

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

struct OrbDrag {
    grab: (f32, f32),
    press_at: Point<f64, Logical>,
    since: Instant,
    press: Press,
}

struct TalkKey {
    keycode: smithay::input::keyboard::Keycode,
    since: Instant,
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
}

fn seconds_of_day() -> f32 {
    let Ok(since_epoch) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return 0.0;
    };
    let secs = since_epoch.as_secs();
    let offset = local_utc_offset_seconds();
    let local = (secs as i64 + offset).rem_euclid(86_400) as f32;
    local + since_epoch.subsec_nanos() as f32 / 1e9
}

fn local_utc_offset_seconds() -> i64 {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff
}

fn corner_rect(
    zone: Rectangle<i32, Logical>,
    corner: Corner,
    size: f32,
    margin: f32,
) -> Option<Rectangle<i32, Logical>> {
    if zone.size.w <= 0 || zone.size.h <= 0 {
        return None;
    }
    let size = size.round().max(1.0) as i32;
    let margin = margin.round().max(0.0) as i32;
    if size + margin * 2 > zone.size.w || size + margin * 2 > zone.size.h {
        return None;
    }

    let (left, top) = (zone.loc.x + margin, zone.loc.y + margin);
    let right = zone.loc.x + zone.size.w - margin - size;
    let bottom = zone.loc.y + zone.size.h - margin - size;
    let loc = match corner {
        Corner::TopLeft => (left, top),
        Corner::TopRight => (right, top),
        Corner::BottomLeft => (left, bottom),
        Corner::BottomRight => (right, bottom),
    };
    Some(Rectangle::new(loc.into(), (size, size).into()))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    pub cursor_pos: (f32, f32),
    pub arrow_alpha: f32,
    pub arrow_angle: f32,
    pub arrow_shrink: f32,
    pub hand: f32,
    pub hide_real_cursor: bool,
}

fn flight_pose(
    ambient: f32,
    pointer: (f32, f32),
    orb_centre: (f32, f32),
    orb_radius: f32,
    second_angle: f32,
) -> Flight {
    let a = ambient.clamp(0.0, 1.0);
    let travel = ease(ramp(a, 0.0, HANDOFF));
    let hand = ease(ramp(a, HANDOFF, 1.0));

    let reach = SECOND_HAND * orb_radius;
    let tip = (
        orb_centre.0 + second_angle.sin() * reach,
        orb_centre.1 - second_angle.cos() * reach,
    );

    let shortest = if second_angle > std::f32::consts::PI {
        second_angle - TAU
    } else {
        second_angle
    };

    Flight {
        cursor_pos: (
            pointer.0 + (tip.0 - pointer.0) * travel,
            pointer.1 + (tip.1 - pointer.1) * travel,
        ),
        arrow_alpha: 1.0 - hand,
        arrow_angle: shortest * travel,
        arrow_shrink: 1.0 - 0.45 * hand,
        hand,
        hide_real_cursor: a > 0.001,
    }
}

/// The face's own square inside the orb's box: where the card morphs from.
pub fn face_rect(orb: [f32; 4]) -> [f32; 4] {
    let inset = orb[2] * 0.5 * (1.0 - FACE);
    [orb[0] + inset, orb[1] + inset, orb[2] - 2.0 * inset, orb[3] - 2.0 * inset]
}

fn nearest_corner(centre: (f32, f32), zone: Rectangle<i32, Logical>) -> Corner {
    let mid_x = zone.loc.x as f32 + zone.size.w as f32 * 0.5;
    let mid_y = zone.loc.y as f32 + zone.size.h as f32 * 0.5;
    match (centre.0 < mid_x, centre.1 < mid_y) {
        (true, true) => Corner::TopLeft,
        (false, true) => Corner::TopRight,
        (true, false) => Corner::BottomLeft,
        (false, false) => Corner::BottomRight,
    }
}

fn clamp_orb(pos: (f32, f32), size: f32, zone: Rectangle<i32, Logical>) -> (f32, f32) {
    let max_x = (zone.loc.x + zone.size.w) as f32 - size;
    let max_y = (zone.loc.y + zone.size.h) as f32 - size;
    (
        pos.0.clamp(zone.loc.x as f32, max_x.max(zone.loc.x as f32)),
        pos.1.clamp(zone.loc.y as f32, max_y.max(zone.loc.y as f32)),
    )
}

impl SpatilState {
    pub fn note_input(&mut self) {
        self.last_input = Instant::now();
    }

    pub fn tick_orb(&mut self, dt_ms: f32) {
        if !self.wgpu_state.orb.enabled || self.orb_stands_aside() {
            if self.orb.expanded {
                self.close_orb();
            }
            self.clear_orb();
            return;
        }
        let params = &self.wgpu_state.orb;

        // Keep awake (the control centre's toggle) holds off Spatil's own idle.
        // Locked, the idle flight would hide the real cursor over the locker.
        let idle = !self.card.keep_awake
            && !self.session_locked()
            && self.last_input.elapsed().as_secs_f32() * 1000.0 >= params.idle_ms;
        let (stiffness, damping) = (
            self.config.animation.spring_stiffness,
            self.config.animation.spring_damping,
        );
        let dt = dt_ms / 1000.0;

        let (hovered, expanded) = (self.orb.hovered, self.orb.expanded);
        self.orb.hover.tick(hovered as u8 as f32, stiffness, damping, dt);
        self.orb.open.tick(expanded as u8 as f32, stiffness, damping, dt);
        let busy = self.agent.phase() != crate::familiar::agent::AgentPhase::Idle;
        let ambient_target = (idle && !hovered && !expanded && !busy) as u8 as f32;
        self.orb.ambient.tick(ambient_target, stiffness, damping, dt);
        let mut look = self.agent.tick(dt_ms, stiffness, damping);
        self.tick_banner(dt_ms);
        let open = self.orb.open.value.clamp(0.0, 1.0);
        self.tick_card(dt_ms, open);
        self.tick_crown(dt_ms);
        self.tick_level(dt_ms);
        let level = self.level_look(&mut look);

        self.advance_holds();
        self.settle_orb(dt);
        let Some(rect) = self.orb_rect() else {
            self.clear_orb();
            return;
        };

        let secs = self.orb.frozen_clock.unwrap_or_else(seconds_of_day);
        let ambient = self.orb.ambient.value.clamp(0.0, 1.0);
        let half = rect.size.w as f32 * 0.5;
        let flight = flight_pose(
            ambient,
            (
                self.pointer_location.x as f32,
                self.pointer_location.y as f32,
            ),
            (rect.loc.x as f32 + half, rect.loc.y as f32 + half),
            half * FACE,
            TAU * (secs / 60.0).fract(),
        );

        self.wgpu_state.orb_frame = Some(OrbFrame {
            rect: [
                rect.loc.x as f32,
                rect.loc.y as f32,
                rect.size.w as f32,
                rect.size.h as f32,
            ],
            seconds_of_day: secs,
            open: self.orb.open.value.clamp(0.0, 1.0),
            hover: self.orb.hover.value.clamp(0.0, 1.0),
            dial: if self.wgpu_state.orb.digits { 0.0 } else { 1.0 },
            ambient,
            hand: flight.hand,
            card: face_rect([rect.loc.x as f32, rect.loc.y as f32, rect.size.w as f32, rect.size.h as f32]),
            card_radius: half * FACE,
            blend: 0.0,
            warn: 0.0,
            facing: self.orb_corner().facing(),
            agent: look,
            crown: Default::default(),
            level,
            surface_alpha: 1.0,
            shadow: [0.0; 3],
            band: Default::default(),
        });

        self.cursor_hidden = flight.hide_real_cursor;
        self.cursor.flight = flight.hide_real_cursor.then_some(FlightCursor {
            pos: flight.cursor_pos,
            alpha: flight.arrow_alpha,
            angle: flight.arrow_angle,
            shrink: flight.arrow_shrink,
        });
    }

    /// A still pointer sends no motion, so a hold is noticed here rather than in the input path.
    fn advance_holds(&mut self) {
        use crate::familiar::agent::AgentEvent;
        let can_talk = self.agent.phase().can_talk();
        if let Some(drag) = self.orb.drag.as_mut() {
            let held_ms = drag.since.elapsed().as_secs_f32() * 1000.0;
            let before = drag.press;
            drag.press = before.advance(held_ms, 0.0, can_talk);
            if before == Press::Pending && drag.press == Press::Hold {
                self.agent.apply(AgentEvent::Hold);
            }
        }
        if let Some(key) = self.orb.talk_key.as_mut()
            && !key.held
            && key.since.elapsed().as_secs_f32() * 1000.0 >= HOLD_MS
            && can_talk
        {
            key.held = true;
            self.agent.apply(AgentEvent::Hold);
        }
    }

    pub fn talk_key_down(&mut self, keycode: smithay::input::keyboard::Keycode) {
        self.orb.talk_key = Some(TalkKey { keycode, since: Instant::now(), held: false });
    }

    pub fn is_talk_key(&self, keycode: smithay::input::keyboard::Keycode) -> bool {
        self.orb.talk_key.as_ref().is_some_and(|k| k.keycode == keycode)
    }

    pub fn talk_key_up(&mut self) {
        let Some(key) = self.orb.talk_key.take() else {
            return;
        };
        if key.held {
            self.agent.apply(crate::familiar::agent::AgentEvent::Release);
        } else {
            self.open_typing("");
        }
    }

    /// Esc while listening: nothing is sent, and the press or key still held is spent.
    pub fn cancel_listening(&mut self) -> bool {
        if !self.agent.apply(crate::familiar::agent::AgentEvent::Cancel) {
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
        let target = (resting.loc.x as f32, resting.loc.y as f32);
        let (stiffness, damping) = (
            self.config.animation.spring_stiffness,
            self.config.animation.spring_damping,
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

    fn clear_orb(&mut self) {
        self.wgpu_state.orb_frame = None;
        self.cursor.flight = None;
        self.cursor_hidden = false;
    }

    pub fn orb_corner(&self) -> Corner {
        self.orb.corner.unwrap_or(self.wgpu_state.orb.corner)
    }

    pub fn orb_zone(&self) -> Rectangle<i32, Logical> {
        layer_map_for_output(&self.output).non_exclusive_zone()
    }

    /// Where the orb rests when shown, and its corner; also while a fullscreen window hides it.
    pub fn orb_home(&self) -> Option<(Rectangle<i32, Logical>, Corner)> {
        let params = &self.wgpu_state.orb;
        if !params.enabled {
            return None;
        }
        let corner = self.orb_corner();
        corner_rect(self.orb_zone(), corner, params.size, params.margin).map(|rect| (rect, corner))
    }

    /// A fullscreen window has the whole screen: the orb and all of Familiar's HUD stand aside.
    pub fn orb_stands_aside(&self) -> bool {
        matches!(self.modal_window(), Some((_, crate::scene::components::WindowState::Fullscreen)))
    }

    fn orb_resting_rect(&self) -> Option<Rectangle<i32, Logical>> {
        if self.orb_stands_aside() {
            return None;
        }
        self.orb_home().map(|(rect, _)| rect)
    }

    pub fn orb_rect(&self) -> Option<Rectangle<i32, Logical>> {
        let resting = self.orb_resting_rect()?;
        let Some(pos) = self.orb.pos else {
            return Some(resting);
        };
        Some(Rectangle::new(
            (pos.0.round() as i32, pos.1.round() as i32).into(),
            resting.size,
        ))
    }

    pub fn set_orb_corner(&mut self, corner: Corner) {
        if self.orb_corner() == corner && self.orb.corner.is_some() {
            return;
        }
        self.orb.corner = Some(corner);
        let mut state = SessionState::load();
        state.shell.familiar_corner = Some(corner.as_str().to_string());
        state.save();
        tracing::info!("familiar moved to {}", corner.as_str());
    }

    pub fn restore_orb_corner(&mut self, state: &SessionState) {
        let Some(name) = state.shell.familiar_corner.as_deref() else {
            return;
        };
        match Corner::parse(name) {
            Some(corner) => self.orb.corner = Some(corner),
            None => tracing::warn!("ignoring unknown saved familiar_corner {name:?}"),
        }
    }

    /// Places the orb for this session only, without touching the saved corner.
    pub fn preview_orb_corner(&mut self, corner: Corner) {
        self.orb.corner = Some(corner);
    }

    pub fn forget_orb_corner(&mut self) {
        if self.orb.corner.take().is_some() {
            let mut state = SessionState::load();
            state.shell.familiar_corner = None;
            state.save();
        }
    }

    pub fn orb_contains(&self, point: Point<f64, Logical>) -> bool {
        let Some(rect) = self.orb_rect() else {
            return false;
        };
        let radius = rect.size.w as f64 * 0.5;
        let cx = rect.loc.x as f64 + radius;
        let cy = rect.loc.y as f64 + radius;
        let (dx, dy) = (point.x - cx, point.y - cy);
        dx * dx + dy * dy <= radius * radius
    }

    /// Stops the clock at `secs` past midnight, so snapshots can be compared with the mockups.
    pub fn freeze_orb_clock(&mut self, secs: f32) {
        self.orb.frozen_clock = Some(secs);
    }

    pub fn orb_expanded(&self) -> bool {
        self.orb.expanded
    }

    pub fn open_orb(&mut self) {
        self.orb.expanded = true;
        self.on_card_opened();
    }

    pub fn close_orb(&mut self) {
        self.orb.expanded = false;
        self.card.power_opened = false;
    }

    pub fn set_orb_hover(&mut self, hovered: bool) {
        self.orb.hovered = hovered;
    }

    pub fn orb_report(&self) -> serde_json::Value {
        let params = &self.wgpu_state.orb;
        let rect = self.orb_rect();
        serde_json::json!({
            "enabled": params.enabled,
            "visible": self.wgpu_state.orb_frame.is_some(),
            "rect": rect.map(|r| [r.loc.x, r.loc.y, r.size.w, r.size.h]),
            "idle_ms": params.idle_ms,
            "idle_for_ms": self.last_input.elapsed().as_millis() as u64,
            "corner": self.orb_corner().as_str(),
            "corner_pinned": self.orb.corner.is_some(),
            "dragging": self.orb.drag.as_ref().is_some_and(|d| d.press == Press::Drag),
            "gesture": self.orb.drag.as_ref().map(|d| d.press.as_str()),
            "talk_key_held": self.orb.talk_key.as_ref().map(|k| k.held),
            "settling": self.orb.pos.is_some() && self.orb.drag.is_none(),
            "hovered": self.orb.hovered,
            "expanded": self.orb.expanded,
            "hover": self.orb.hover.value,
            "open": self.orb.open.value,
            "ambient": self.orb.ambient.value,
            "hand": self.wgpu_state.orb_frame.as_ref().map_or(0.0, |f| f.hand),
            "cursor_hidden": self.cursor_hidden,
            "cursor_flying": self.cursor.flight.is_some_and(|f| f.alpha > 0.002),
            "seconds_of_day": seconds_of_day(),
            "agent": self.agent.report(),
            "banner": self.banner_report(),
            "notifications": self.notify_report(),
            "crown": self.crown_report(),
            "card": self.card_report(),
        })
    }

    pub fn orb_press(&mut self, point: Point<f64, Logical>) -> bool {
        if !self.orb_contains(point) {
            self.orb.expanded = false;
            return false;
        }
        let Some(rect) = self.orb_rect() else {
            return false;
        };
        self.orb.drag = Some(OrbDrag {
            grab: (
                rect.loc.x as f32 - point.x as f32,
                rect.loc.y as f32 - point.y as f32,
            ),
            press_at: point,
            since: Instant::now(),
            press: Press::Pending,
        });
        true
    }

    pub fn orb_dragging(&self) -> bool {
        self.orb.drag.is_some()
    }

    pub fn orb_drag_motion(&mut self, point: Point<f64, Logical>) -> bool {
        let can_talk = self.agent.phase().can_talk();
        let Some(drag) = self.orb.drag.as_mut() else {
            return false;
        };
        let (dx, dy) = (point.x - drag.press_at.x, point.y - drag.press_at.y);
        let held_ms = drag.since.elapsed().as_secs_f32() * 1000.0;
        let before = drag.press;
        drag.press = before.advance(held_ms, (dx * dx + dy * dy).sqrt(), can_talk);
        let target = (point.x as f32 + drag.grab.0, point.y as f32 + drag.grab.1);
        match drag.press {
            Press::Drag => {}
            Press::Hold if before == Press::Pending => {
                self.agent.apply(crate::familiar::agent::AgentEvent::Hold);
                return true;
            }
            _ => return true,
        }

        let size = self.wgpu_state.orb.size;
        let zone = self.orb_zone();
        self.orb.expanded = false;
        self.orb.pos = Some(clamp_orb(target, size, zone));
        self.orb.pos_velocity = (0.0, 0.0);
        true
    }

    pub fn orb_release(&mut self) -> bool {
        use crate::familiar::agent::{AgentEvent, AgentPhase};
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
            Press::Pending => self.open_orb(),
            Press::Drag => {
                if let Some(pos) = self.orb.pos {
                    let half = self.wgpu_state.orb.size * 0.5;
                    let centre = (pos.0 + half, pos.1 + half);
                    let corner = nearest_corner(centre, self.orb_zone());
                    self.set_orb_corner(corner);
                }
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "../tests/familiar/orb.rs"]
mod tests;
