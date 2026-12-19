use super::*;

fn key(code: u32, pressed: bool) -> WakeInput {
    WakeInput::Key { code, pressed }
}

#[test]
fn with_the_screen_on_everything_is_delivered() {
    let mut gate = WakeGate::default();
    for input in [key(30, true), key(30, false), WakeInput::Motion, WakeInput::TouchDown(0), WakeInput::GestureBegin] {
        assert_eq!(gate.gate(input, false), Gate::Deliver, "{input:?}");
    }
}

#[test]
fn a_key_wakes_and_its_release_is_consumed_too() {
    let mut gate = WakeGate::default();
    assert_eq!(gate.gate(key(30, true), true), Gate::Wake);
    assert_eq!(gate.gate(key(30, false), false), Gate::Consume);
    assert_eq!(gate.gate(key(30, true), false), Gate::Deliver);
    assert_eq!(gate.gate(key(30, false), false), Gate::Deliver);
}

#[test]
fn a_release_alone_does_not_wake() {
    let mut gate = WakeGate::default();
    assert_eq!(gate.gate(key(125, false), true), Gate::Deliver);
    assert_eq!(gate.gate(WakeInput::Button { code: 272, pressed: false }, true), Gate::Deliver);
}

#[test]
fn other_keys_held_meanwhile_are_theirs() {
    let mut gate = WakeGate::default();
    assert_eq!(gate.gate(key(30, true), true), Gate::Wake);
    assert_eq!(gate.gate(key(31, true), false), Gate::Deliver);
    assert_eq!(gate.gate(key(31, false), false), Gate::Deliver);
    assert_eq!(gate.gate(key(30, false), false), Gate::Consume);
}

#[test]
fn a_button_wakes_and_its_release_is_consumed() {
    let mut gate = WakeGate::default();
    let button = |pressed| WakeInput::Button { code: 272, pressed };
    assert_eq!(gate.gate(button(true), true), Gate::Wake);
    assert_eq!(gate.gate(button(false), false), Gate::Consume);
    assert_eq!(gate.gate(button(true), false), Gate::Deliver);
}

#[test]
fn motion_and_scroll_wake() {
    let mut gate = WakeGate::default();
    assert_eq!(gate.gate(WakeInput::Motion, true), Gate::Wake);
    assert_eq!(gate.gate(WakeInput::Motion, false), Gate::Deliver);
    assert_eq!(gate.gate(WakeInput::Scroll, true), Gate::Wake);
}

#[test]
fn a_touch_that_wakes_is_consumed_until_it_lifts() {
    let mut gate = WakeGate::default();
    assert_eq!(gate.gate(WakeInput::TouchDown(0), true), Gate::Wake);
    assert_eq!(gate.gate(WakeInput::TouchMotion(0), false), Gate::Consume);
    assert_eq!(gate.gate(WakeInput::TouchDown(1), false), Gate::Deliver);
    assert_eq!(gate.gate(WakeInput::TouchMotion(1), false), Gate::Deliver);
    assert_eq!(gate.gate(WakeInput::TouchUp(0), false), Gate::Consume);
    assert_eq!(gate.gate(WakeInput::TouchMotion(0), false), Gate::Deliver);
    assert_eq!(gate.gate(WakeInput::TouchUp(1), false), Gate::Deliver);
}

#[test]
fn a_cancel_ends_a_consumed_touch() {
    let mut gate = WakeGate::default();
    gate.gate(WakeInput::TouchDown(0), true);
    assert_eq!(gate.gate(WakeInput::TouchCancel, false), Gate::Consume);
    assert_eq!(gate.gate(WakeInput::TouchCancel, false), Gate::Deliver);
}

#[test]
fn a_gesture_that_wakes_is_consumed_to_its_end() {
    let mut gate = WakeGate::default();
    assert_eq!(gate.gate(WakeInput::GestureBegin, true), Gate::Wake);
    assert_eq!(gate.gate(WakeInput::GestureMore { end: false }, false), Gate::Consume);
    assert_eq!(gate.gate(WakeInput::GestureMore { end: true }, false), Gate::Consume);
    assert_eq!(gate.gate(WakeInput::GestureMore { end: false }, false), Gate::Deliver);
}
