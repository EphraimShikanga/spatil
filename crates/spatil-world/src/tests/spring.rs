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
