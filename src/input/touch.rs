//! The touchscreen: each touch point owned by what it landed on, on both backends.

use std::collections::HashMap;

use hecs::Entity;
use smithay::backend::input::{ButtonState, TouchSlot};
use smithay::input::touch::{
    DownEvent, GrabStartData, MotionEvent, OrientationEvent, ShapeEvent, TouchGrab, TouchInnerHandle, UpEvent,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Serial};
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::input::drag::BTN_LEFT;
use crate::input::raycast::{raycast_entity, surface_point};
use crate::state::SpatilState;

#[derive(Debug, Clone, PartialEq)]
enum Owner {
    /// A client surface; `plane` is the entity whose plane motion is cast onto (none for
    /// layer and lock surfaces, which are flat in screen space).
    Client { surface: WlSurface, origin: Point<f64, Logical>, plane: Option<Entity> },
    /// Drives the pointer over Familiar's HUD.
    Hud,
    World,
    /// Drives a client's move or resize.
    WindowGrab,
    Ignored,
}

impl Owner {
    fn name(&self) -> &'static str {
        match self {
            Owner::Client { .. } => "client",
            Owner::Hud => "hud",
            Owner::World => "world",
            Owner::WindowGrab => "window_grab",
            Owner::Ignored => "ignored",
        }
    }
}

#[derive(Debug, Clone)]
struct TouchPoint {
    at: Point<f64, Logical>,
    owner: Owner,
}

#[derive(Default)]
pub struct TouchRuntime {
    points: HashMap<TouchSlot, TouchPoint>,
    hud: Option<TouchSlot>,
}

/// smithay's default touch grab sends every later finger to the first finger's surface;
/// here each finger keeps its own, and the first down's serial still names the grab.
struct TouchPoints {
    start: GrabStartData<SpatilState>,
    points: usize,
}

type TouchFocus = Option<(WlSurface, Point<f64, Logical>)>;

fn per_finger_down(
    grab: &mut dyn TouchGrab<SpatilState>,
    data: &mut SpatilState,
    handle: &mut TouchInnerHandle<'_, SpatilState>,
    focus: TouchFocus,
    event: &DownEvent,
    seq: Serial,
) {
    handle.down(data, focus.clone(), event, seq);
    let start = GrabStartData { focus, slot: event.slot, location: event.location };
    handle.set_grab(grab, data, event.serial, TouchPoints { start, points: 1 });
}

pub fn default_touch_grab() -> Box<dyn TouchGrab<SpatilState>> {
    Box::new(TouchIdle)
}

struct TouchIdle;

impl TouchGrab<SpatilState> for TouchIdle {
    fn down(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &DownEvent, seq: Serial) {
        per_finger_down(self, data, handle, focus, event, seq);
    }
    fn up(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &UpEvent, seq: Serial) {
        handle.up(data, event, seq);
    }
    fn motion(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &MotionEvent, seq: Serial) {
        handle.motion(data, focus, event, seq);
    }
    fn frame(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.frame(data, seq);
    }
    fn cancel(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.cancel(data, seq);
    }
    fn shape(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &ShapeEvent, seq: Serial) {
        handle.shape(data, event, seq);
    }
    fn orientation(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &OrientationEvent, seq: Serial) {
        handle.orientation(data, event, seq);
    }
    fn start_data(&self) -> &GrabStartData<SpatilState> {
        unreachable!("the idle grab is never active")
    }
    fn unset(&mut self, _data: &mut SpatilState) {}
}

impl TouchGrab<SpatilState> for TouchPoints {
    fn down(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &DownEvent, seq: Serial) {
        handle.down(data, focus, event, seq);
        self.points += 1;
    }
    fn up(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &UpEvent, seq: Serial) {
        handle.up(data, event, seq);
        self.points = self.points.saturating_sub(1);
        if self.points == 0 {
            handle.unset_grab(self, data);
        }
    }
    fn motion(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &MotionEvent, seq: Serial) {
        handle.motion(data, focus, event, seq);
    }
    fn frame(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.frame(data, seq);
    }
    fn cancel(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.cancel(data, seq);
        handle.unset_grab(self, data);
    }
    fn shape(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &ShapeEvent, seq: Serial) {
        handle.shape(data, event, seq);
    }
    fn orientation(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &OrientationEvent, seq: Serial) {
        handle.orientation(data, event, seq);
    }
    fn start_data(&self) -> &GrabStartData<SpatilState> {
        &self.start
    }
    fn unset(&mut self, _data: &mut SpatilState) {}
}

/// A client's move or resize, driven by the finger that asked for it.
struct WindowTouchGrab {
    start: GrabStartData<SpatilState>,
}

impl TouchGrab<SpatilState> for WindowTouchGrab {
    fn down(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &DownEvent, seq: Serial) {
        handle.down(data, focus, event, seq);
    }
    fn up(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &UpEvent, seq: Serial) {
        handle.up(data, event, seq);
        if event.slot == self.start.slot {
            handle.unset_grab(self, data);
        }
    }
    fn motion(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, focus: TouchFocus, event: &MotionEvent, seq: Serial) {
        if event.slot != self.start.slot {
            handle.motion(data, focus, event, seq);
            return;
        }
        // The grabbing finger's motion arrives in screen space (see `dispatch_touch_motion`).
        if !data.update_drag(event.location) {
            data.update_resize(event.location);
        }
    }
    fn frame(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.frame(data, seq);
    }
    fn cancel(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, seq: Serial) {
        handle.cancel(data, seq);
        handle.unset_grab(self, data);
    }
    fn shape(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &ShapeEvent, seq: Serial) {
        handle.shape(data, event, seq);
    }
    fn orientation(&mut self, data: &mut SpatilState, handle: &mut TouchInnerHandle<'_, SpatilState>, event: &OrientationEvent, seq: Serial) {
        handle.orientation(data, event, seq);
    }
    fn start_data(&self) -> &GrabStartData<SpatilState> {
        &self.start
    }
    // Runs inside the touch handle's lock: nothing reached from here may touch it.
    fn unset(&mut self, data: &mut SpatilState) {
        data.end_window_grab();
    }
}

impl SpatilState {
    /// winit's touches are in window pixels, the space its cursor uses; it has no frames.
    pub fn handle_touch(&mut self, touch: winit::event::Touch) {
        let slot = TouchSlot::from(Some(touch.id as u32));
        let at: Point<f64, Logical> = (touch.location.x, touch.location.y).into();
        match touch.phase {
            winit::event::TouchPhase::Started => self.dispatch_touch_down(slot, at),
            winit::event::TouchPhase::Moved => self.dispatch_touch_motion(slot, at),
            winit::event::TouchPhase::Ended => self.dispatch_touch_up(slot),
            winit::event::TouchPhase::Cancelled => self.dispatch_touch_cancel(),
        }
        self.dispatch_touch_frame();
    }

    /// Familiar's HUD at `point`, where a touch acts as the pointer.
    fn hud_at(&self, point: Point<f64, Logical>) -> bool {
        self.menu_is_open()
            || self.orb_contains(point)
            || self.card_contains(point)
            || self.banner_contains(point)
            || self.crown_contains(point)
            || self.level_contains(point)
            || self.module_at(point).is_some()
    }

    fn touch_route(&mut self, at: Point<f64, Logical>, serial: Serial) -> Owner {
        if self.session_locked() {
            return match self.lock_surface_under_pointer() {
                Some(surface) => Owner::Client { surface, origin: (0.0, 0.0).into(), plane: None },
                None => Owner::Ignored,
            };
        }
        if self.hud_at(at) {
            return if self.touch.hud.is_none() { Owner::Hud } else { Owner::Ignored };
        }
        if let Some((surface, local)) = self.layer_surface_under(at) {
            self.focus_at(at, serial);
            return Owner::Client { surface, origin: at - local, plane: None };
        }
        if let Some(hit) = raycast_entity(self, at) {
            // A touch on a minimized window brings it back rather than reaching the app.
            if self.restore_window(self.window_entity(hit.entity)) {
                return Owner::Ignored;
            }
            self.focus_at(at, serial);
            return Owner::Client { surface: hit.surface, origin: at - hit.local_point, plane: Some(hit.entity) };
        }
        Owner::World
    }

    pub fn dispatch_touch_down(&mut self, slot: TouchSlot, at: Point<f64, Logical>) {
        self.note_input();
        self.cursor.touched = true;
        let serial = SERIAL_COUNTER.next_serial();
        let owner = self.touch_route(at, serial);
        self.touch.points.insert(slot, TouchPoint { at, owner: owner.clone() });
        match owner {
            Owner::Hud => {
                self.touch.hud = Some(slot);
                self.dispatch_pointer_motion_absolute(at.x, at.y);
                self.dispatch_pointer_button(BTN_LEFT, ButtonState::Pressed);
            }
            Owner::Client { surface, origin, .. } => {
                let Some(touch) = self.seat.get_touch() else {
                    return;
                };
                let time = self.input_time();
                touch.down(self, Some((surface, origin)), &DownEvent { slot, location: at, serial, time });
            }
            _ => {}
        }
    }

    pub fn dispatch_touch_motion(&mut self, slot: TouchSlot, at: Point<f64, Logical>) {
        self.note_input();
        let Some(point) = self.touch.points.get_mut(&slot) else {
            return;
        };
        point.at = at;
        let owner = point.owner.clone();
        let location = match owner {
            Owner::Hud => {
                self.dispatch_pointer_motion_absolute(at.x, at.y);
                return;
            }
            Owner::World | Owner::Ignored => return,
            Owner::WindowGrab => at,
            Owner::Client { origin, plane: Some(entity), .. } => {
                // smithay subtracts the origin it was given at down; add the plane point back.
                match surface_point(self, entity, at) {
                    Some(local) => origin + local,
                    None => return,
                }
            }
            Owner::Client { plane: None, .. } => at,
        };
        if let Some(touch) = self.seat.get_touch() {
            let time = self.input_time();
            touch.motion(self, None, &MotionEvent { slot, location, time });
        }
    }

    pub fn dispatch_touch_up(&mut self, slot: TouchSlot) {
        self.note_input();
        let Some(point) = self.touch.points.remove(&slot) else {
            return;
        };
        match point.owner {
            Owner::Hud => {
                self.touch.hud = None;
                self.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
            }
            Owner::Client { .. } | Owner::WindowGrab => {
                if let Some(touch) = self.seat.get_touch() {
                    let (serial, time) = (SERIAL_COUNTER.next_serial(), self.input_time());
                    touch.up(self, &UpEvent { slot, serial, time });
                }
            }
            _ => {}
        }
    }

    pub fn dispatch_touch_cancel(&mut self) {
        self.note_input();
        if self.touch.hud.take().is_some() {
            self.dispatch_pointer_button(BTN_LEFT, ButtonState::Released);
        }
        self.touch.points.clear();
        if let Some(touch) = self.seat.get_touch() {
            touch.cancel(self);
        }
    }

    pub fn dispatch_touch_frame(&mut self) {
        if let Some(touch) = self.seat.get_touch() {
            touch.frame(self);
        }
    }

    /// A client's move or resize named a touch-down serial: the finger's slot and the grab's
    /// start, when that touch is on `toplevel`.
    pub fn client_touch_grab_start(
        &self,
        toplevel: &ToplevelSurface,
        serial: Serial,
    ) -> Option<GrabStartData<SpatilState>> {
        let touch = self.seat.get_touch()?;
        if !touch.has_grab(serial) {
            return None;
        }
        let start = touch.grab_start_data()?;
        let (focus, _) = start.focus.as_ref()?;
        let root = self.root_surface(focus);
        if !crate::handlers::compositor::tree_contains(toplevel.wl_surface(), &root) {
            return None;
        }
        self.touch.points.contains_key(&start.slot).then_some(start)
    }

    /// Where the finger of a touch grab is now.
    pub fn touch_grab_point(&self, start: &GrabStartData<SpatilState>) -> Point<f64, Logical> {
        self.touch.points.get(&start.slot).map_or(start.location, |p| p.at)
    }

    pub fn install_window_touch_grab(&mut self, start: GrabStartData<SpatilState>, serial: Serial) {
        if let Some(point) = self.touch.points.get_mut(&start.slot) {
            point.owner = Owner::WindowGrab;
        }
        if let Some(touch) = self.seat.get_touch() {
            touch.set_grab(self, WindowTouchGrab { start }, serial);
        }
    }

    pub fn touch_command(&mut self, phase: &str, args: &[f32]) -> bool {
        let slot = TouchSlot::from(args.first().map(|s| *s as u32));
        let at = || -> Option<Point<f64, Logical>> { Some((*args.get(1)? as f64, *args.get(2)? as f64).into()) };
        match phase {
            "down" => self.dispatch_touch_down(slot, match at() { Some(p) => p, None => return false }),
            "motion" => self.dispatch_touch_motion(slot, match at() { Some(p) => p, None => return false }),
            "up" => self.dispatch_touch_up(slot),
            "cancel" => self.dispatch_touch_cancel(),
            _ => return false,
        }
        self.dispatch_touch_frame();
        true
    }

    pub fn touch_report(&self) -> serde_json::Value {
        let points: Vec<_> = self
            .touch
            .points
            .iter()
            .map(|(slot, p)| serde_json::json!({ "slot": i32::from(*slot), "at": [p.at.x, p.at.y], "owner": p.owner.name() }))
            .collect();
        serde_json::json!({
            "points": points,
            "hud": self.touch.hud.map(i32::from),
            "cursor_touched": self.cursor.touched,
        })
    }
}
