use super::*;
use spatil_config::SpatilConfig;

fn shell() -> Shell {
    let mut config = SpatilConfig::default();
    config.animation.enabled = false;
    let mut shell = Shell::new(&config);
    shell.zone = crate::geom::Rect::new(0, 0, 1920, 1080);
    shell
}

fn asked(people: &[&str]) -> Asked {
    Asked {
        from: Some("Kitty".into()),
        wants: "Authentication is needed to run a program".into(),
        people: people.iter().map(|name| name.to_string()).collect(),
        facts: vec![("Action", "org.example.run".into())],
    }
}

fn open(people: &[&str]) -> Shell {
    let mut shell = shell();
    shell.open_password(asked(people), None);
    shell.password_wanted("Password: ");
    let _ = shell.tick_orb(16.0);
    shell.now_ms = NO_ENTER_MS;
    shell
}

#[test]
fn the_field_is_named_after_the_person_or_as_the_system_calls_it() {
    assert_eq!(label("Password: ", "Sam"), "Password for Sam");
    assert_eq!(label("", "Sam"), "Password for Sam");
    assert_eq!(label("Verification code: ", "Sam"), "Verification code");
}

#[test]
fn enter_gives_what_was_typed_and_nothing_when_nothing_was() {
    let mut shell = open(&["Sam"]);
    assert_eq!(shell.password_key(PasswordKey::Enter), None);
    shell.password_letters(4);
    assert_eq!(shell.password_key(PasswordKey::Enter), Some(Did::Answer));
    shell.password_checks();
    assert_eq!(shell.password_key(PasswordKey::Enter), None, "one answer at a time");
    assert!(!shell.password.takes_text());
    assert_eq!(shell.password_key(PasswordKey::Escape), Some(Did::Refuse));
}

/// A card that comes while you type to an app must not take that line's Enter as an answer.
#[test]
fn an_enter_meant_for_an_app_answers_nothing() {
    let mut shell = open(&["Sam"]);
    shell.now_ms = shell.password.opened_ms + NO_ENTER_MS - 1.0;
    shell.password_letters(4);
    assert_eq!(shell.password_key(PasswordKey::Enter), None);
    shell.now_ms += 1.0;
    assert_eq!(shell.password_key(PasswordKey::Enter), Some(Did::Answer));
}

#[test]
fn tab_goes_through_everything_and_round() {
    let mut shell = open(&["Sam", "Amina"]);
    let mut seen = vec![shell.password.spot()];
    for _ in 0..5 {
        shell.password_key(PasswordKey::Next);
        seen.push(shell.password.spot());
    }
    assert_eq!(seen, [Spot::Field, Spot::Details, Spot::Refuse, Spot::Allow, Spot::Person(0), Spot::Field]);
    shell.password_key(PasswordKey::Previous);
    assert_eq!(shell.password.spot(), Spot::Person(0));
    assert_eq!(shell.password_key(PasswordKey::Up), None);
    assert_eq!(shell.password_key(PasswordKey::Down), Some(Did::Person(1)));
    shell.password_starts(1);
    shell.password_wanted("Password: ");
    assert_eq!(shell.password.label, "Password for Amina");
    assert_eq!(shell.password.spot(), Spot::Person(1), "the keys stay where they were");
    assert_eq!(shell.password_key(PasswordKey::Down), None);
}

#[test]
fn space_and_enter_press_what_the_ring_is_on() {
    let mut shell = open(&["Sam"]);
    shell.password_key(PasswordKey::Next);
    shell.password_key(PasswordKey::Space);
    assert!(shell.password.facts);
    shell.password_key(PasswordKey::Next);
    assert_eq!(shell.password_key(PasswordKey::Space), Some(Did::Refuse));
    shell.password_letters(1);
    assert!(shell.password.at_the_field(), "typing goes to the field from anywhere");
}

#[test]
fn a_wrong_one_empties_the_field_and_says_so() {
    let mut shell = open(&["Sam"]);
    shell.password_letters(4);
    shell.password_checks();
    shell.password_wrong();
    assert_eq!((shell.password.letters, shell.password.says()), (0, vec![(WRONG.to_string(), true)]));
    assert!(shell.password.has_field(), "the field stays while the system gets ready again");
    shell.password_said("(10 minutes left to unlock)", false);
    assert_eq!(shell.password.says().len(), 2);
    shell.password_said("2 attempts left", true);
    assert!(!shell.password.says().iter().any(|(words, _)| words == WRONG), "the system's own words are enough");
    shell.password_checks();
    assert!(shell.password.says().is_empty());
}

#[test]
fn a_finger_needs_no_field_and_a_broken_check_can_be_tried_again() {
    let mut shell = shell();
    shell.open_password(asked(&["Sam"]), None);
    shell.password_said("Place your finger on the reader", false);
    let _ = shell.tick_orb(16.0);
    shell.now_ms = NO_ENTER_MS;
    assert!(!shell.password.has_field() && !shell.password.takes_text());
    assert_eq!(shell.password.spots(), [Spot::Details, Spot::Refuse]);
    assert_eq!(shell.password_key(PasswordKey::Enter), Some(Did::Refuse), "the ring is on it");
    shell.password_broken();
    assert_eq!(shell.password_key(PasswordKey::Enter), Some(Did::Again));
    shell.password_starts(0);
    assert!(shell.password.has_field() && shell.password.says().is_empty());
}

#[test]
fn caps_lock_is_said_only_where_there_is_a_field() {
    let mut shell = open(&["Sam"]);
    shell.password_keyboard(true, None);
    assert_eq!(shell.password.says(), [(CAPS.to_string(), false)]);
    shell.password_broken();
    assert_eq!(shell.password.says(), [(BROKEN.to_string(), true)]);
}

#[test]
fn the_card_stays_on_a_small_screen_with_its_buttons_in_sight() {
    let font = SpatilConfig::default().shell.font;
    let mut password = PasswordRuntime { asked: asked(&["a", "b", "c", "d", "e", "f"]), facts: true, phase: Phase::Wants, ..Default::default() };
    for (w, h) in [(1920.0, 1080.0), (960.0, 540.0), (640.0, 360.0), (400.0, 300.0)] {
        let zone = [0.0, 0.0, w, h];
        let [x, y, width, head] = stand(zone).head;
        let (_, rest) = password.room(&font, zone);
        assert!(x >= EDGE && x + width <= w - EDGE + 0.5, "{w}: {x} {width}");
        assert!(y >= EDGE && y + head + rest <= h - EDGE + 1.0 && rest >= FOOT, "{h}: {y} {rest}");
    }
    let zone = [0.0, 0.0, 640.0, 360.0];
    assert!(password.furthest(&font, zone) > 0.0);
    for at in [Spot::Field, Spot::Person(0)] {
        password.at = Some(at);
        password.show_spot(&font, zone);
        let (parts, _) = password.parts(&font, WIDTH);
        let of = |part: &Part| matches!((part, at), (Part::Field, Spot::Field) | (Part::Person(0), Spot::Person(_)));
        let rect = parts.iter().find(|(part, _)| of(part)).unwrap().1;
        let sight = password.room(&font, zone).1 - 12.0 - FOOT;
        assert!(rect[1] >= password.scrolls_to && rect[1] + rect[3] <= password.scrolls_to + sight, "{at:?} is out of sight");
    }
}

#[test]
fn the_reports_never_tell_how_much_was_typed() {
    let mut shell = open(&["Sam"]);
    shell.password_letters(3);
    let _ = shell.tick_orb(16.0);
    let few = (shell.password_report(), shell.password_contents(), shell.orb_report()["password"].clone());
    shell.password_letters(19);
    let _ = shell.tick_orb(16.0);
    assert_eq!(few, (shell.password_report(), shell.password_contents(), shell.orb_report()["password"].clone()));
}

#[test]
fn it_comes_even_when_the_orb_is_turned_off_and_then_leaves_nothing() {
    let mut shell = shell();
    shell.params.enabled = false;
    let _ = shell.tick_orb(16.0);
    assert!(shell.frame.is_none());
    shell.open_password(asked(&["Sam"]), None);
    let _ = shell.tick_orb(16.0);
    assert!(shell.frame.is_some() && shell.password.pose.is_some());
    shell.close_password();
    let _ = shell.tick_orb(16.0);
    let _ = shell.tick_orb(16.0);
    assert!(shell.frame.is_none());
}

#[test]
fn it_waits_for_the_drawer_to_give_the_orb_back() {
    let mut config = SpatilConfig::default();
    config.animation.enabled = true;
    let mut shell = Shell::new(&config);
    shell.zone = crate::geom::Rect::new(0, 0, 1920, 1080);
    shell.open_drawer(None);
    (0..200).for_each(|_| { let _ = shell.tick_orb(16.0); });
    assert!(shell.drawer.flown());
    shell.open_password(asked(&["Sam"]), None);
    let mut both = false;
    for _ in 0..200 {
        let _ = shell.tick_orb(16.0);
        both |= shell.drawer.flown() && shell.password.flown();
    }
    assert!(!both && shell.password.flown() && !shell.drawer.out());
}
