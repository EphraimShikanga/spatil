use super::*;

fn ready() -> Travelling {
    Travelling { phase: Phase::Ready { moved: (0.0, 0.0), spent: false }, alone: true, ..Default::default() }
}

#[test]
fn a_few_pixels_of_drift_are_not_a_trip() {
    let mut travel = ready();
    assert!(!travel.drift((2.0, 0.0).into()));
    assert!(!travel.drift((-2.0, 1.0).into()), "back where it started");
    assert!(!travel.drift((3.0, 0.0).into()));
    assert!(travel.drift((2.0, 0.0).into()));
}

#[test]
fn the_mouse_starts_nothing_without_the_modifier_alone_or_once_it_is_spent() {
    let far = Point::from((50.0, 0.0));
    assert!(!Travelling::default().drift(far));
    assert!(!Travelling { alone: false, ..ready() }.drift(far));
    let mut spent = ready();
    spent.spend();
    assert!(!spent.drift(far));
    assert!(spent.takes_key(FORWARD, false), "the keys still walk");
}

#[test]
fn a_binding_wins_until_you_are_on_the_way() {
    let mut travel = ready();
    assert!(travel.takes_key(FORWARD, false));
    assert!(!travel.takes_key(FORWARD, true));
    assert!(!travel.takes_key(24, false), "Q is not a walking key");
    travel.phase = Phase::Going { at: (0.0, 0.0).into() };
    assert!(travel.takes_key(FORWARD, true));
    assert!(!Travelling::default().takes_key(FORWARD, false));
}

#[test]
fn two_keys_walk_no_faster_than_one_and_opposites_stand_still() {
    let mut travel = ready();
    travel.keys = vec![FORWARD, RIGHT];
    let (forward, right) = travel.heading();
    assert!((forward.hypot(right) - 1.0).abs() < 1e-6 && forward > 0.0 && right > 0.0);
    travel.keys = vec![FORWARD, BACK, LEFT];
    assert_eq!(travel.heading(), (0.0, -1.0));
}

#[test]
fn only_the_world_modifier_counts() {
    let logo = ModifiersState { logo: true, caps_lock: true, num_lock: true, ..Default::default() };
    assert!(only(Modifier::Logo, &logo));
    assert!(!only(Modifier::Alt, &logo));
    assert!(!only(Modifier::Logo, &ModifiersState { shift: true, ..logo }));
}
