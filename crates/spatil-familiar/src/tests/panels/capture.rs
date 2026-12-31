use super::*;
use crate::system::Request;

fn panel() -> Familiar {
    let mut familiar = Familiar::new(&spatil_config::SpatilConfig::default());
    familiar.sources.capture = Source::Live;
    familiar.open_orb();
    familiar.card_push(crate::card::Panel::Capture);
    familiar
}

fn walk(kind: CaptureKind, from: Target, chosen: &[Target], keys: &[PanelKey]) -> Target {
    let rows = stops(kind);
    keys.iter().fold(from, |at, key| led_to(&rows, &at, chosen, *key))
}

#[test]
fn every_part_of_both_sides_is_reached_by_keys() {
    for kind in [CaptureKind::Screenshot, CaptureKind::Recording] {
        let all = stops(kind).concat();
        for key in [PanelKey::Next, PanelKey::Previous] {
            let mut seen = vec![all[0].clone()];
            while seen.len() < all.len() {
                seen.push(walk(kind, seen.last().unwrap().clone(), &[], &[key]));
            }
            assert!(all.iter().all(|stop| seen.contains(stop)), "{kind:?} {key:?}");
            assert_eq!(walk(kind, seen.pop().unwrap(), &[], &[key]), all[0]);
        }
    }
}

#[test]
fn arrows_go_the_way_they_point() {
    use PanelKey::*;
    let to = Target::CaptureTarget;
    let picture = |from, keys: &[PanelKey]| walk(CaptureKind::Screenshot, from, &[Target::CaptureKind(0), to(1)], keys);
    assert_eq!(picture(to(0), &[Right, Down, Left]), to(2));
    assert_eq!(picture(to(3), &[Up, Up, Up]), Target::CaptureKind(1));
    assert_eq!(picture(to(3), &[Down; 9]), Target::CapturePrimary);
    let video = |from, keys: &[PanelKey]| walk(CaptureKind::Recording, from, &[Target::CaptureKind(1), to(3), Target::CaptureSound(1)], keys);
    assert_eq!(video(to(0), &[Right, Right, Right]), to(3));
    assert_eq!(video(Target::CaptureDelay, &[Up]), to(3), "to the one that is chosen");
    assert_eq!(video(Target::CaptureCursor, &[Down, Right]), Target::CaptureSound(2));
    assert_eq!(video(Target::CaptureSound(3), &[Down, Down]), Target::CapturePrimary);
    assert_eq!(video(Target::CaptureClipboard, &[Down]), Target::CapturePrimary, "of the other side");
}

#[test]
fn enter_twice_takes_what_the_panel_was_left_on() {
    let mut familiar = panel();
    assert!(!familiar.panel_has_keys(), "opened by mouse, the app under it keeps the keys");
    familiar.set_capture("workspace", 5, true, false);
    familiar.use_panel_by_keys();
    assert_eq!(familiar.card.capture_at, Some(Target::CaptureTarget(2)));
    familiar.panel_key(PanelKey::Press);
    assert_eq!(familiar.card.capture_at, Some(Target::CapturePrimary));
    familiar.requests.clear();
    familiar.panel_key(PanelKey::Press);
    assert_eq!(familiar.requests, [Request::Capture]);
    assert!(!familiar.orb_expanded(), "the card is out of the way");
    assert_eq!((familiar.capture_delay_s(), familiar.capture.cursor, familiar.capture.clipboard), (5, true, false));
}

#[test]
fn each_side_keeps_its_own_cursor() {
    let mut familiar = panel();
    familiar.set_recording("window", 3, true, "both", false);
    familiar.set_capture("area", 0, false, true);
    familiar.show_recording_side();
    familiar.capture_activate(Target::CaptureCursor);
    familiar.choice_made("capture-delay", 2);
    assert_eq!((familiar.capture.video.cursor, familiar.capture.cursor), (false, false));
    assert_eq!((familiar.video_delay_s(), familiar.capture_delay_s()), (5, 0));
    familiar.show_screenshot_side();
    familiar.capture_activate(Target::CaptureCursor);
    assert_eq!((familiar.capture.video.cursor, familiar.capture.cursor), (false, true));
    assert_eq!((familiar.capture.video.target, familiar.capture.target), (CaptureTarget::Window, CaptureTarget::Area));
    familiar.set_recording("workspace", 0, true, "the sea", false);
    assert_eq!((familiar.capture.video.target, familiar.capture.video.sound), (CaptureTarget::Window, Sound::Both), "a workspace isn't recorded");
}

#[test]
fn the_button_starts_a_recording_or_stops_the_one_that_runs() {
    let mut familiar = panel();
    familiar.show_recording_side();
    familiar.use_panel_by_keys();
    familiar.panel_key(PanelKey::Press);
    familiar.requests.clear();
    familiar.panel_key(PanelKey::Press);
    assert_eq!(familiar.requests, [Request::Record]);
    assert!(!familiar.orb_expanded());

    let mut familiar = panel();
    familiar.show_recording_side();
    let running = crate::recording::Running { target: CaptureTarget::View, microphone: true, silenced: false, seconds: Some(9), saving: false, trouble: None };
    familiar.recording = Some(running);
    assert_eq!(familiar.capture_primary(), ("Stop recording".into(), "Recording your screen · 0:09".into()));
    familiar.use_panel_by_keys();
    familiar.requests.clear();
    familiar.panel_key(PanelKey::Press);
    assert_eq!(familiar.requests, [Request::StopRecording], "Enter once");
}

#[test]
fn the_side_that_records_says_when_the_processor_does_it() {
    let mut familiar = panel();
    familiar.show_recording_side();
    let (before, height) = (familiar.capture_remark(), familiar.capture_height());
    familiar.set_recording("view", 0, true, "computer", true);
    assert_eq!((before, familiar.capture_remark()), (None, Some(BY_PROCESSOR)));
    assert_eq!(familiar.capture_height(), height + HINT_LINE, "it has room of its own");
    familiar.show_screenshot_side();
    assert_eq!(familiar.capture_remark(), None);
}

#[test]
fn what_you_change_is_kept_and_nonsense_is_not() {
    let mut familiar = panel();
    familiar.capture_activate(Target::CaptureTarget(1));
    familiar.capture_activate(Target::CaptureCursor);
    familiar.choice_made("capture-delay", 3);
    assert_eq!(familiar.requests.iter().filter(|r| **r == Request::SaveCapture).count(), 3);
    assert_eq!((familiar.capture.target, familiar.capture.cursor, familiar.capture_delay_s()), (CaptureTarget::Area, true, 10));
    familiar.set_capture("the moon", 7, false, true);
    assert_eq!((familiar.capture.target, familiar.capture_delay_s()), (CaptureTarget::Area, 0));
}

#[test]
fn a_message_that_comes_while_the_card_closes_waits_for_it() {
    let mut familiar = panel();
    familiar.close_orb();
    // As drawing it leaves it.
    familiar.card.rect = Some([0.0, 0.0, 380.0, 400.0]);
    familiar.banner.arrival = Some((crate::sample::Alert::default(), 0.0));
    (0..60).for_each(|_| familiar.tick_banner(16.0));
    assert!(familiar.banner.arrival.is_some() && !familiar.banner.shows(), "it waits, unseen");
    familiar.card.rect = None;
    familiar.tick_banner(16.0);
    assert!(familiar.banner.arrival.is_some() && familiar.banner.shows());
    familiar.open_orb();
    familiar.tick_banner(16.0);
    assert!(familiar.banner.arrival.is_none(), "an open card has it in Alerts");
}
