//! The pointer grab behind a client's interactive move and resize.

use smithay::input::pointer::{
    AxisFrame, ButtonEvent, Focus, GestureHoldBeginEvent, GestureHoldEndEvent,
    GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent,
    GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData,
    MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Serial};
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::state::SpatilState;

pub struct WindowGrab {
    start: GrabStartData<SpatilState>,
}

type Focused = Option<(WlSurface, Point<f64, Logical>)>;

impl PointerGrab<SpatilState> for WindowGrab {
    fn motion(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        _focus: Focused,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
    }

    fn relative_motion(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        _focus: Focused,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, None, event);
    }

    fn button(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        if handle.current_pressed().is_empty() {
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn axis(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        details: AxisFrame,
    ) {
        handle.axis(data, details);
    }

    fn frame(&mut self, data: &mut SpatilState, handle: &mut PointerInnerHandle<'_, SpatilState>) {
        handle.frame(data);
    }

    fn gesture_swipe_begin(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &GestureSwipeBeginEvent,
    ) {
        handle.gesture_swipe_begin(data, event);
    }

    fn gesture_swipe_update(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &GestureSwipeUpdateEvent,
    ) {
        handle.gesture_swipe_update(data, event);
    }

    fn gesture_swipe_end(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &GestureSwipeEndEvent,
    ) {
        handle.gesture_swipe_end(data, event);
    }

    fn gesture_pinch_begin(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &GesturePinchBeginEvent,
    ) {
        handle.gesture_pinch_begin(data, event);
    }

    fn gesture_pinch_update(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &GesturePinchUpdateEvent,
    ) {
        handle.gesture_pinch_update(data, event);
    }

    fn gesture_pinch_end(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &GesturePinchEndEvent,
    ) {
        handle.gesture_pinch_end(data, event);
    }

    fn gesture_hold_begin(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &GestureHoldBeginEvent,
    ) {
        handle.gesture_hold_begin(data, event);
    }

    fn gesture_hold_end(
        &mut self,
        data: &mut SpatilState,
        handle: &mut PointerInnerHandle<'_, SpatilState>,
        event: &GestureHoldEndEvent,
    ) {
        handle.gesture_hold_end(data, event);
    }

    fn start_data(&self) -> &GrabStartData<SpatilState> {
        &self.start
    }

    // Runs inside the pointer's lock: nothing reached from here may touch the pointer.
    fn unset(&mut self, data: &mut SpatilState) {
        data.end_window_grab();
    }
}

impl SpatilState {
    /// The click grab a client's move/resize request must name: same serial, pressed on
    /// that toplevel (or one of its popups or subsurfaces).
    pub fn client_grab_start(
        &self,
        toplevel: &ToplevelSurface,
        serial: Serial,
    ) -> Option<GrabStartData<SpatilState>> {
        let pointer = self.seat.get_pointer()?;
        if !pointer.has_grab(serial) {
            return None;
        }
        let start = pointer.grab_start_data()?;
        let (focus, _) = start.focus.as_ref()?;
        let root = self.root_surface(focus);
        crate::handlers::compositor::tree_contains(toplevel.wl_surface(), &root)
            .then_some(start)
    }

    pub fn install_window_grab(&mut self, start: GrabStartData<SpatilState>, serial: Serial) {
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.set_grab(self, WindowGrab { start }, serial, Focus::Clear);
        }
    }

    pub fn window_grab_active(&self) -> bool {
        self.seat
            .get_pointer()
            .and_then(|p| p.with_grab(|_, grab| grab.is::<WindowGrab>()))
            .unwrap_or(false)
    }

    /// Keeps smithay's pointer location current while a window grab owns the motion.
    pub fn follow_window_grab(&mut self) {
        if !self.window_grab_active() {
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let location = self.pointer_location;
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.input_time();
        pointer.motion(self, None, &MotionEvent { location, serial, time });
        pointer.frame(self);
    }

    pub fn end_window_grab(&mut self) {
        if self.drag.as_ref().is_some_and(|drag| drag.client) {
            self.end_drag();
        }
        self.end_resize();
    }
}
