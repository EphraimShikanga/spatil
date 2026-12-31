use super::*;

fn running() -> Running {
    Running { target: CaptureTarget::View, microphone: false, silenced: false, seconds: Some(84), saving: false, trouble: None }
}

#[test]
fn it_says_what_is_recorded_and_for_how_long() {
    assert_eq!(running().says(), "Recording your screen · 1:24");
    assert_eq!(Running { target: CaptureTarget::Window, seconds: Some(3723), ..running() }.says(), "Recording one window · 1:02:03");
    assert_eq!(Running { target: CaptureTarget::Area, seconds: None, ..running() }.says(), "Starting to record part of your screen");
    assert_eq!(Running { saving: true, microphone: true, ..running() }.says(), "Saving the recording");
}

#[test]
fn a_microphone_is_said_in_words_and_only_while_it_hears() {
    assert_eq!(running().adds(), None);
    let heard = Running { microphone: true, ..running() };
    assert_eq!(heard.adds().as_deref(), Some("Your microphone is on"));
    assert_eq!(Running { silenced: true, ..heard.clone() }.adds().as_deref(), Some("Microphone off"));
    assert_eq!(Running { saving: true, ..heard.clone() }.adds(), None);
    let lost = Running { trouble: Some("The microphone stopped".into()), ..heard };
    assert_eq!(lost.adds().as_deref(), Some("The microphone stopped"));
}
