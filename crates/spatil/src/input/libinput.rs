use smithay::backend::input::{
    Axis, AxisSource, Event, GestureBeginEvent, GestureEndEvent, GesturePinchUpdateEvent,
    GestureSwipeUpdateEvent, InputEvent, Switch, SwitchState, SwitchToggleEvent, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
    PointerMotionEvent, AbsolutePositionEvent, TouchEvent,
};
use smithay::utils::{Logical, Point};
use smithay::backend::libinput::LibinputInputBackend;
use smithay::input::pointer::AxisFrame;

use crate::input::gestures::GestureKind;
use crate::state::SpatilState;

impl SpatilState {
    pub fn process_input_event(&mut self, event: InputEvent<LibinputInputBackend>) {
        match event {
            InputEvent::PointerMotion { .. } | InputEvent::PointerMotionAbsolute { .. } => self.saw_input(),
            _ if is_activity(&event) => self.note_input(),
            _ => {}
        }
        match event {
            InputEvent::Keyboard { event } => {
                // key_code() is already the xkb keycode (evdev + 8).
                self.dispatch_key(event.key_code(), event.state());
            }
            InputEvent::PointerMotion { event } => {
                // The accelerated delta moves the cursor; raw feels sluggish.
                self.dispatch_pointer_motion_relative(event.delta(), event.delta_unaccel(), event.time());
            }
            InputEvent::PointerButton { event } => {
                self.dispatch_pointer_button(event.button_code(), event.state());
            }
            InputEvent::PointerAxis { event } => {
                let frame = axis_frame(&event, self.input_time());
                self.dispatch_pointer_axis(frame);
            }

            InputEvent::GestureSwipeBegin { event } => self.gesture_begin(GestureKind::Swipe, event.fingers()),
            InputEvent::GestureSwipeUpdate { event } => self.gesture_swipe_update(event.delta()),
            InputEvent::GestureSwipeEnd { event } => self.gesture_end(GestureKind::Swipe, event.cancelled()),
            InputEvent::GesturePinchBegin { event } => self.gesture_begin(GestureKind::Pinch, event.fingers()),
            InputEvent::GesturePinchUpdate { event } => {
                self.gesture_pinch_update(event.delta(), event.scale(), event.rotation())
            }
            InputEvent::GesturePinchEnd { event } => self.gesture_end(GestureKind::Pinch, event.cancelled()),
            InputEvent::GestureHoldBegin { event } => self.gesture_begin(GestureKind::Hold, event.fingers()),
            InputEvent::GestureHoldEnd { event } => self.gesture_end(GestureKind::Hold, event.cancelled()),
            InputEvent::SwitchToggle { event } => {
                // The libinput event's inherent `switch()` returns the raw libinput enum.
                let on = SwitchToggleEvent::<LibinputInputBackend>::state(&event) == SwitchState::On;
                match SwitchToggleEvent::<LibinputInputBackend>::switch(&event) {
                    Some(Switch::Lid) => self.dispatch_lid(on),
                    Some(Switch::TabletMode) => self.dispatch_tablet_mode(on),
                    _ => {}
                }
            }
            InputEvent::TouchDown { event } => {
                let at = self.touch_point(&event);
                self.dispatch_touch_down(event.slot(), at);
            }
            InputEvent::TouchMotion { event } => {
                let at = self.touch_point(&event);
                self.dispatch_touch_motion(event.slot(), at);
            }
            InputEvent::TouchUp { event } => self.dispatch_touch_up(event.slot()),
            InputEvent::TouchCancel { .. } => self.dispatch_touch_cancel(),
            InputEvent::TouchFrame { .. } => self.dispatch_touch_frame(),
            InputEvent::DeviceAdded { device } => self.device_added(device),
            InputEvent::DeviceRemoved { device } => self.device_removed(&device),
            _ => {}
        }
    }
}

impl SpatilState {
    /// The touchscreen spans the primary output.
    fn touch_point<E: AbsolutePositionEvent<LibinputInputBackend>>(&self, event: &E) -> Point<f64, Logical> {
        let (w, h) = self.primary_size();
        let origin = self.outputs.primary().map_or_else(Point::default, |o| o.position.to_f64());
        self.seen_through(origin + Point::from((event.x_transformed(w as i32), event.y_transformed(h as i32))))
    }
}

fn axis_frame(
    event: &<LibinputInputBackend as smithay::backend::input::InputBackend>::PointerAxisEvent,
    time: u32,
) -> AxisFrame {
    let source = event.source();
    let mut frame = AxisFrame::new(time).source(source);
    for axis in [Axis::Horizontal, Axis::Vertical] {
        if source == AxisSource::Wheel
            && let Some(steps) = event.amount_v120(axis)
        {
            frame = frame.v120(axis, steps as i32);
        }
        match event.amount(axis) {
            Some(0.0) => frame = frame.stop(axis),
            Some(value) => frame = frame.value(axis, value),
            None => {}
        }
    }
    frame
}

/// Every event is someone at the machine except devices coming and going, frame ends and the
/// switches, whose lid opening counts in `dispatch_lid`.
fn is_activity(event: &InputEvent<LibinputInputBackend>) -> bool {
    !matches!(
        event,
        InputEvent::DeviceAdded { .. }
            | InputEvent::DeviceRemoved { .. }
            | InputEvent::TouchFrame { .. }
            | InputEvent::SwitchToggle { .. }
            | InputEvent::Special(_)
    )
}
