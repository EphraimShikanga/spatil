use super::*;
use crate::keys::PanelKey;
use crate::keys::tests::draw;
use crate::system::Request;

fn panel() -> Shell {
    let mut shell = Shell::new(&spatil_config::SpatilConfig::default());
    shell.sources.capture = Source::Live;
    shell.open_orb();
    shell.card_push(crate::card::Panel::Capture);
    shell
}

#[test]
fn enter_twice_takes_what_the_panel_was_left_on() {
    let mut shell = panel();
    assert!(!shell.panel_has_keys(), "opened by mouse, the app under it keeps the keys");
    shell.set_capture("workspace", 5, true, false);
    shell.take_keys();
    draw(&mut shell);
    assert_eq!(shell.keys_at(), Some(&Target::CaptureTarget(2)));
    shell.panel_key(PanelKey::Press);
    draw(&mut shell);
    assert_eq!(shell.keys_at(), Some(&Target::CapturePrimary));
    shell.requests.clear();
    shell.panel_key(PanelKey::Press);
    assert_eq!(shell.requests, [Request::Capture]);
    assert!(!shell.orb_expanded(), "the card is out of the way");
    assert_eq!((shell.capture_delay_s(), shell.capture.cursor, shell.capture.clipboard), (5, true, false));
}

#[test]
fn each_side_keeps_its_own_cursor() {
    let mut shell = panel();
    shell.set_recording("window", 3, true, "both", false);
    shell.set_capture("area", 0, false, true);
    shell.show_recording_side();
    shell.capture_activate(Target::CaptureCursor);
    shell.choice_made("capture-delay", 2);
    assert_eq!((shell.capture.video.cursor, shell.capture.cursor), (false, false));
    assert_eq!((shell.video_delay_s(), shell.capture_delay_s()), (5, 0));
    shell.show_screenshot_side();
    shell.capture_activate(Target::CaptureCursor);
    assert_eq!((shell.capture.video.cursor, shell.capture.cursor), (false, true));
    assert_eq!((shell.capture.video.target, shell.capture.target), (CaptureTarget::Window, CaptureTarget::Area));
    shell.set_recording("workspace", 0, true, "the sea", false);
    assert_eq!((shell.capture.video.target, shell.capture.video.sound), (CaptureTarget::Window, Sound::Both), "a workspace isn't recorded");
}

#[test]
fn the_button_starts_a_recording_or_stops_the_one_that_runs() {
    let mut shell = panel();
    shell.show_recording_side();
    shell.take_keys();
    draw(&mut shell);
    shell.panel_key(PanelKey::Press);
    draw(&mut shell);
    shell.requests.clear();
    shell.panel_key(PanelKey::Press);
    assert_eq!(shell.requests, [Request::Record]);
    assert!(!shell.orb_expanded());

    let mut shell = panel();
    shell.show_recording_side();
    let running = crate::recording::Running { target: CaptureTarget::View, microphone: true, silenced: false, seconds: Some(9), saving: false, trouble: None };
    shell.recording = Some(running);
    assert_eq!(shell.capture_primary(), ("Stop recording".into(), "Recording your screen · 0:09".into()));
    shell.take_keys();
    draw(&mut shell);
    shell.requests.clear();
    shell.panel_key(PanelKey::Press);
    assert_eq!(shell.requests, [Request::StopRecording], "Enter once");
}

#[test]
fn the_side_that_records_says_when_the_processor_does_it() {
    let mut shell = panel();
    shell.show_recording_side();
    let (before, height) = (shell.capture_remark(), shell.capture_height());
    shell.set_recording("view", 0, true, "computer", true);
    assert_eq!((before, shell.capture_remark()), (None, Some(BY_PROCESSOR)));
    assert_eq!(shell.capture_height(), height + HINT_LINE, "it has room of its own");
    shell.show_screenshot_side();
    assert_eq!(shell.capture_remark(), None);
}

#[test]
fn what_you_change_is_kept_and_nonsense_is_not() {
    let mut shell = panel();
    shell.capture_activate(Target::CaptureTarget(1));
    shell.capture_activate(Target::CaptureCursor);
    shell.choice_made("capture-delay", 3);
    assert_eq!(shell.requests.iter().filter(|r| **r == Request::SaveCapture).count(), 3);
    assert_eq!((shell.capture.target, shell.capture.cursor, shell.capture_delay_s()), (CaptureTarget::Area, true, 10));
    shell.set_capture("the moon", 7, false, true);
    assert_eq!((shell.capture.target, shell.capture_delay_s()), (CaptureTarget::Area, 0));
}

#[test]
fn a_message_that_comes_while_the_card_closes_waits_for_it() {
    let mut shell = panel();
    shell.close_orb();
    // As drawing it leaves it.
    shell.card.rect = Some([0.0, 0.0, 380.0, 400.0]);
    shell.banner.arrival = Some((crate::sample::Alert::default(), 0.0));
    (0..60).for_each(|_| { let _ = shell.tick_banner(16.0); });
    assert!(shell.banner.arrival.is_some() && !shell.banner.shows(), "it waits, unseen");
    shell.card.rect = None;
    let _ = shell.tick_banner(16.0);
    assert!(shell.banner.arrival.is_some() && shell.banner.shows());
    shell.open_orb();
    let _ = shell.tick_banner(16.0);
    assert!(shell.banner.arrival.is_none(), "an open card has it in Alerts");
}
