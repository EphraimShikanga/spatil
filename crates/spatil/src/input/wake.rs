//! Waking a screen that is off: the input that wakes it, and the rest of that press, are consumed.

use std::collections::HashSet;

/// One input, as the gate sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeInput {
    Key { code: u32, pressed: bool },
    Button { code: u32, pressed: bool },
    Motion,
    Scroll,
    TouchDown(i32),
    TouchMotion(i32),
    TouchUp(i32),
    TouchCancel,
    GestureBegin,
    /// A gesture's update or end.
    GestureMore { end: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Deliver,
    /// Part of an input that woke the screen.
    Consume,
    /// Turn the screen on, and deliver nothing.
    Wake,
}

#[derive(Debug, Default)]
pub struct WakeGate {
    keys: HashSet<u32>,
    buttons: HashSet<u32>,
    touches: HashSet<i32>,
    gesture: bool,
}

impl WakeGate {
    pub fn gate(&mut self, input: WakeInput, screen_off: bool) -> Gate {
        let wakes = screen_off
            && matches!(
                input,
                WakeInput::Key { pressed: true, .. }
                    | WakeInput::Button { pressed: true, .. }
                    | WakeInput::Motion
                    | WakeInput::Scroll
                    | WakeInput::TouchDown(_)
                    | WakeInput::GestureBegin
            );
        match input {
            WakeInput::Key { code, pressed: true } if wakes => {
                self.keys.insert(code);
            }
            WakeInput::Key { code, pressed: false } if self.keys.remove(&code) => return Gate::Consume,
            WakeInput::Button { code, pressed: true } if wakes => {
                self.buttons.insert(code);
            }
            WakeInput::Button { code, pressed: false } if self.buttons.remove(&code) => return Gate::Consume,
            WakeInput::TouchDown(slot) if wakes => {
                self.touches.insert(slot);
            }
            WakeInput::TouchMotion(slot) if self.touches.contains(&slot) => return Gate::Consume,
            WakeInput::TouchUp(slot) if self.touches.remove(&slot) => return Gate::Consume,
            WakeInput::TouchCancel if !self.touches.is_empty() => {
                self.touches.clear();
                return Gate::Consume;
            }
            WakeInput::GestureBegin if wakes => self.gesture = true,
            WakeInput::GestureMore { end } if self.gesture => {
                self.gesture = !end;
                return Gate::Consume;
            }
            _ => {}
        }
        if wakes { Gate::Wake } else { Gate::Deliver }
    }
}

#[cfg(test)]
#[path = "../tests/input/wake.rs"]
mod tests;
