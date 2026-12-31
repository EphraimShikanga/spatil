use super::*;
use cgmath::{InnerSpace, Zero};

#[test]
fn the_tether_settles_without_overshoot() {
    let goal = Vector3::new(1.0, 0.0, 0.0);
    let (mut position, mut velocity) = (Vector3::zero(), Vector3::zero());
    let mut furthest: f32 = 0.0;
    for _ in 0..120 {
        (position, velocity) = critical_spring_step(position, velocity, goal, 160.0, 1.0 / 60.0);
        furthest = furthest.max(position.x);
    }
    assert!((position - goal).magnitude() < 1e-3, "{position:?}");
    assert!(furthest <= 1.0 + 1e-3, "overshot to {furthest}");
    // A stalled 50 ms frame on a very stiff tether still lands, rather than exploding.
    let (stiff, _) = critical_spring_step(Vector3::zero(), Vector3::zero(), goal, 5000.0, 0.05);
    assert!(stiff.x.is_finite() && stiff.x <= 1.0 + 1e-3, "{stiff:?}");
}

#[test]
fn a_spring_that_ends_says_so_and_is_there() {
    let (mut pos, mut vel, mut moves) = (0.0, 0.0, true);
    let mut steps = 0;
    while moves {
        (pos, vel, moves) = spring_to(pos, vel, 1.0, 220.0, 26.0, 1.0 / 60.0, 1.0 / 2048.0);
        steps += 1;
        assert!(steps < 120, "still at {pos} after two seconds");
    }
    assert_eq!((pos, vel), (1.0, 0.0), "exactly, or it would be drawn a little off for good");
    assert_eq!(spring_to(1.0, 0.0, 1.0, 220.0, 26.0, 1.0 / 60.0, 1.0 / 2048.0), (1.0, 0.0, false));
}

#[test]
fn a_spring_that_flies_through_its_target_goes_on() {
    let (_, _, moves) = spring_to(1.0, 5.0, 1.0, 220.0, 5.0, 1.0 / 60.0, 1.0 / 2048.0);
    assert!(moves);
}
