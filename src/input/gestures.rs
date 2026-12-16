//! Touchpad gestures: forwarded to the client under the pointer.

use smithay::delegate_pointer_gestures;
use smithay::input::pointer::{
    GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
    GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

use crate::state::SpatilState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureKind {
    Swipe,
    Pinch,
    Hold,
}

impl SpatilState {
    pub fn gesture_begin(&mut self, kind: GestureKind, fingers: u32) {
        self.note_input();
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.input_time());
        match kind {
            GestureKind::Swipe => pointer.gesture_swipe_begin(self, &GestureSwipeBeginEvent { serial, time, fingers }),
            GestureKind::Pinch => pointer.gesture_pinch_begin(self, &GesturePinchBeginEvent { serial, time, fingers }),
            GestureKind::Hold => pointer.gesture_hold_begin(self, &GestureHoldBeginEvent { serial, time, fingers }),
        }
    }

    pub fn gesture_swipe_update(&mut self, delta: Point<f64, Logical>) {
        if let Some(pointer) = self.seat.get_pointer() {
            let time = self.input_time();
            pointer.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time, delta });
        }
    }

    pub fn gesture_pinch_update(&mut self, delta: Point<f64, Logical>, scale: f64, rotation: f64) {
        if let Some(pointer) = self.seat.get_pointer() {
            let time = self.input_time();
            pointer.gesture_pinch_update(self, &GesturePinchUpdateEvent { time, delta, scale, rotation });
        }
    }

    pub fn gesture_end(&mut self, kind: GestureKind, cancelled: bool) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.input_time());
        match kind {
            GestureKind::Swipe => pointer.gesture_swipe_end(self, &GestureSwipeEndEvent { serial, time, cancelled }),
            GestureKind::Pinch => pointer.gesture_pinch_end(self, &GesturePinchEndEvent { serial, time, cancelled }),
            GestureKind::Hold => pointer.gesture_hold_end(self, &GestureHoldEndEvent { serial, time, cancelled }),
        }
    }
}

delegate_pointer_gestures!(SpatilState);
