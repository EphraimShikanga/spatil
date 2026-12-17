use super::*;
use cgmath::{Deg, One, Rotation3};

fn parent(rotation: Quaternion<f32>) -> ParentPose {
    ParentPose {
        translation: Vector3::new(0.3, -0.2, -1.0),
        rotation,
        scale: Vector3::new(0.8, 0.6, 1.0),
        size: (800, 600),
        opacity: 1.0,
    }
}

fn close(a: Vector3<f32>, b: Vector3<f32>) -> bool {
    (a - b).magnitude() < 1e-4
}

#[test]
fn a_centred_dialog_floats_straight_out_of_its_parent() {
    let facing = parent(Quaternion::one());
    assert!(close(target(&facing, (0.0, 0.0), DIALOG_GAP), facing.translation + Vector3::new(0.0, 0.0, DIALOG_GAP)));

    // Reclined flat on the floor, the parent faces up: so does the gap.
    let reclined = parent(Quaternion::from_angle_x(Deg(-90.0)));
    let goal = target(&reclined, (0.0, 0.0), DIALOG_GAP);
    assert!(close(goal, reclined.translation + Vector3::new(0.0, DIALOG_GAP, 0.0)), "{goal:?}");

    // The top-right quarter of the face, a quarter of the window in from the centre.
    let corner = target(&facing, (0.25, 0.25), DIALOG_GAP);
    assert!(close(corner, facing.translation + Vector3::new(0.2, 0.15, DIALOG_GAP)), "{corner:?}");
}

#[test]
fn re_pinning_finds_the_spot_a_target_came_from() {
    for rotation in [Quaternion::one(), Quaternion::from_angle_y(Deg(35.0)) * Quaternion::from_angle_x(Deg(-60.0))] {
        let pose = parent(rotation);
        for spot in [(0.0, 0.0), (0.4, -0.3), (-1.2, 0.9)] {
            let back = spot_of(&pose, target(&pose, spot, DIALOG_GAP));
            assert!((back.0 - spot.0).abs() < 1e-4 && (back.1 - spot.1).abs() < 1e-4, "{spot:?} -> {back:?}");
        }
    }
    let far = spot_of(&parent(Quaternion::one()), Vector3::new(40.0, 0.0, 0.0));
    assert_eq!(far.0, MAX_SPOT, "a dialog flung away is pinned back within reach");
}

#[test]
fn a_dialog_shares_its_parents_pixel_size() {
    let pose = parent(Quaternion::one());
    let scale = dialog_scale(&pose, (400, 200), 1.0);
    assert!(close(scale, Vector3::new(0.4, 0.2, 1.0)), "{scale:?}");
    // A parent shown twice as big per pixel shows its dialog twice as big too.
    let doubled = ParentPose { scale: pose.scale * 2.0, ..pose };
    assert!(close(dialog_scale(&doubled, (400, 200), 1.0), Vector3::new(0.8, 0.4, 1.0)));
    assert!(close(dialog_scale(&pose, (400, 200), RISE_FROM), Vector3::new(0.2, 0.1, 1.0)));
}

#[test]
fn the_tether_settles_without_overshoot() {
    let goal = Vector3::new(1.0, 0.0, 0.0);
    let (mut position, mut velocity) = (Vector3::zero(), Vector3::zero());
    let mut furthest: f32 = 0.0;
    for _ in 0..120 {
        (position, velocity) = spring_step(position, velocity, goal, 160.0, 1.0 / 60.0);
        furthest = furthest.max(position.x);
    }
    assert!((position - goal).magnitude() < 1e-3, "{position:?}");
    assert!(furthest <= 1.0 + 1e-3, "overshot to {furthest}");
    // A stalled 50 ms frame on a very stiff tether still lands, rather than exploding.
    let (stiff, _) = spring_step(Vector3::zero(), Vector3::zero(), goal, 5000.0, 0.05);
    assert!(stiff.x.is_finite() && stiff.x <= 1.0 + 1e-3, "{stiff:?}");
}

#[test]
fn a_dialog_clears_its_parents_menus() {
    assert_eq!(gap_for(None), DIALOG_GAP);
    assert_eq!(gap_for(Some(0)), DIALOG_GAP);
    let deep = gap_for(Some(6));
    assert!(deep > 7.0 * POPUP_LIFT, "{deep} must be in front of a 7th-level menu");
}

#[test]
fn dialogs_are_posed_parents_first() {
    let mut world = World::new();
    let [window, dialog, nested, other] = [(); 4].map(|_| world.spawn(()));
    let parents = HashMap::from([(nested, dialog), (dialog, window), (other, window)]);
    let ordered = by_level(&parents);
    let level = |e| ordered.iter().find(|(d, ..)| *d == e).map(|(.., l)| *l);
    assert_eq!(level(dialog), Some(1));
    assert_eq!(level(other), Some(1));
    assert_eq!(level(nested), Some(2));
    let at = |e| ordered.iter().position(|(d, ..)| *d == e).unwrap();
    assert!(at(dialog) < at(nested));

    // A cycle that slipped through still ends.
    let a = world.spawn(());
    let b = world.spawn(());
    let looped = by_level(&HashMap::from([(a, b), (b, a)]));
    assert!(looped.iter().all(|(.., l)| *l <= MAX_LEVEL));
}
