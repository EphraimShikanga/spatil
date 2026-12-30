use super::*;
use crate::system::Request;

fn panel() -> Familiar {
    let mut familiar = Familiar::new(&spatil_config::SpatilConfig::default());
    familiar.sources.capture = Source::Live;
    familiar.open_orb();
    familiar.card_push(crate::card::Panel::Capture);
    familiar
}

#[test]
fn every_part_of_the_panel_is_reached_by_keys() {
    let tour: Vec<usize> = std::iter::successors(Some(0), |at| Some(led_to(*at, PanelKey::Next))).take(STOPS.len() + 1).collect();
    assert_eq!(tour, [0, 1, 2, 3, 4, 5, 6, 7, 0]);
    assert_eq!(led_to(0, PanelKey::Previous), PRIMARY);
    let arrows = |from, keys: &[PanelKey]| keys.iter().fold(from, |at, key| led_to(at, *key));
    use PanelKey::*;
    assert_eq!(arrows(0, &[Right, Down, Left]), 2);
    assert_eq!(arrows(3, &[Down, Down, Down, Down, Down]), PRIMARY);
    assert_eq!(arrows(1, &[Up, Right]), 1);
    assert_eq!(arrows(DELAY, &[Up, Up]), 1);
}

#[test]
fn enter_twice_takes_what_the_panel_was_left_on() {
    let mut familiar = panel();
    assert!(!familiar.panel_has_keys(), "opened by mouse, the app under it keeps the keys");
    familiar.set_capture("workspace", 5, true, false);
    familiar.use_panel_by_keys();
    assert_eq!(familiar.card.capture_at, Some(2));
    familiar.panel_key(PanelKey::Press);
    assert_eq!(familiar.card.capture_at, Some(PRIMARY));
    familiar.requests.clear();
    familiar.panel_key(PanelKey::Press);
    assert_eq!(familiar.requests, [Request::Capture]);
    assert!(!familiar.orb_expanded(), "the card is out of the way");
    assert_eq!((familiar.capture_delay_s(), familiar.capture.cursor, familiar.capture.clipboard), (5, true, false));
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
