use super::*;

fn pose_at(x: f32) -> AnimSnapshot {
    let mut transform = Transform::default();
    transform.translation = Vector3::new(x, 0.0, 0.0);
    AnimSnapshot::of(&transform)
}

#[test]
fn presenting_again_mid_return_does_not_creep() {
    let mut world = World::new();
    let window = spawn_at(&mut world, 0.0);
    let home = pose_at(0.0);
    let presented = pose_at(3.0);
    for _ in 0..10 {
        let saved = resting_pose(&world, window).unwrap();
        assert!(saved.translation.x.abs() < 1e-5, "home drifted to {:?}", saved.translation);
        let now = AnimSnapshot::of(&world.get::<&Transform>(window).unwrap());
        tween_entity(&mut world, window, now, presented, 280.0, Easing::EaseOutCubic, OnComplete::Remove);
        update(&mut world, 300.0);
        let now = AnimSnapshot::of(&world.get::<&Transform>(window).unwrap());
        tween_entity(&mut world, window, now, home, 280.0, Easing::EaseOutCubic, OnComplete::Remove);
        // Pressed again before the return finishes: the window is visibly short of home.
        update(&mut world, 200.0);
        assert!(world.get::<&Transform>(window).unwrap().translation.x > 0.01);
    }
}

#[test]
fn a_settling_window_rests_at_its_spring_anchor() {
    let mut world = World::new();
    let window = spawn_at(&mut world, 1.0);
    let spring = Spring { anchor: Vector3::new(2.0, 0.0, 5.0), axis: None, stiffness: 1.0, damping: 1.0 };
    world.insert(window, (Velocity::linear(Vector3::new(1.0, 0.0, 0.0)), spring)).unwrap();
    assert_eq!(resting_pose(&world, window).unwrap().translation, Vector3::new(2.0, 0.0, 5.0));
    let axis = Spring { anchor: Vector3::new(9.0, 0.0, 5.0), axis: Some(Vector3::unit_z()), stiffness: 1.0, damping: 1.0 };
    world.insert_one(window, axis).unwrap();
    assert_eq!(resting_pose(&world, window).unwrap().translation, Vector3::new(1.0, 0.0, 5.0));
}

fn physics() -> Physics {
    Physics { damping: 0.02, spring_stiffness: 220.0, spring_damping: 22.0 }
}

fn spawn_at(world: &mut World, x: f32) -> Entity {
    world.spawn((Transform {
        translation: Vector3::new(x, 0.0, 0.0),
        ..Transform::default()
    },))
}

#[test]
fn a_throw_glides_on_and_damps_to_rest_where_it_lands() {
    let mut world = World::new();
    let e = spawn_at(&mut world, 0.0);
    world.insert_one(e, Velocity::linear(Vector3::new(2.0, 0.0, 0.0))).unwrap();

    for _ in 0..600 {
        integrate(&mut world, 16.0, physics());
    }

    let x = world.get::<&Transform>(e).unwrap().translation.x;
    // It kept gliding forward, then stopped somewhere ahead -- it is NOT pulled
    // back to where it started (the layout-slot model this phase removed).
    assert!(x > 0.4, "throw should carry the window forward, landed at {x}");
    assert!(
        world.get::<&Velocity>(e).is_err(),
        "a rested window must drop its Velocity"
    );
}

#[test]
fn a_spring_settles_on_its_anchor() {
    let mut world = World::new();
    let e = spawn_at(&mut world, 1.0);
    world.insert_one(e, Velocity::linear(Vector3::new(0.0, 0.0, 0.0))).unwrap();
    world
        .insert_one(
            e,
            Spring {
                anchor: Vector3::new(0.0, 0.0, 0.0),
                axis: None,
                stiffness: 220.0,
                damping: 22.0,
            },
        )
        .unwrap();

    for _ in 0..600 {
        integrate(&mut world, 16.0, physics());
    }

    let x = world.get::<&Transform>(e).unwrap().translation.x;
    assert!(x.abs() < 0.01, "spring should settle on its anchor, rested at {x}");
}

#[test]
fn an_axis_spring_leaves_the_perpendicular_throw_alone() {
    // The drag-release case: settle the lift toward you (Z) without
    // cancelling the in-plane throw (X).
    let mut world = World::new();
    let e = world.spawn((Transform {
        translation: Vector3::new(0.0, 0.0, 0.5),
        ..Transform::default()
    },));
    world.insert_one(e, Velocity::linear(Vector3::new(2.0, 0.0, 0.0))).unwrap();
    world
        .insert_one(
            e,
            Spring {
                anchor: Vector3::new(0.0, 0.0, 0.0),
                axis: Some(Vector3::new(0.0, 0.0, 1.0)),
                stiffness: 220.0,
                damping: 22.0,
            },
        )
        .unwrap();

    for _ in 0..600 {
        integrate(&mut world, 16.0, physics());
    }

    let t = world.get::<&Transform>(e).unwrap();
    assert!(t.translation.z.abs() < 0.01, "lift should settle, z = {}", t.translation.z);
    assert!(t.translation.x > 0.4, "throw should survive, x = {}", t.translation.x);
}

#[test]
fn a_tween_suspends_physics() {
    let mut world = World::new();
    let e = spawn_at(&mut world, 0.0);
    world.insert_one(e, Velocity::linear(Vector3::new(5.0, 0.0, 0.0))).unwrap();

    let resting = AnimSnapshot::of(&world.get::<&Transform>(e).unwrap());
    tween_entity(&mut world, e, resting, resting, 100.0, Easing::Linear, OnComplete::Remove);
    integrate(&mut world, 16.0, physics());

    assert_eq!(world.get::<&Transform>(e).unwrap().translation.x, 0.0);
}

#[test]
fn snapshot_lerp_interpolates_linearly() {
    let a = AnimSnapshot {
        translation: Vector3::new(0.0, 0.0, 0.0),
        rotation: Quaternion::new(1.0, 0.0, 0.0, 0.0),
        scale: Vector3::new(1.0, 1.0, 1.0),
        opacity: 0.0,
    };
    let mut b = a;
    b.translation = Vector3::new(2.0, 4.0, 6.0);
    b.opacity = 1.0;
    let m = a.lerp(&b, 0.5);
    assert_eq!(m.translation, Vector3::new(1.0, 2.0, 3.0));
    assert!((m.opacity - 0.5).abs() < 1e-6);
}

#[test]
fn a_window_opens_and_closes_along_the_way_it_faces() {
    use cgmath::{Deg, Rotation3};
    let mut resting = pose_at(1.0);
    resting.rotation = Quaternion::from_angle_y(Deg(90.0));
    // Its front is +X, so it comes from, and goes to, -X.
    for away in [open_start(SceneMode::Aether, &resting), close_end(SceneMode::Aether, &resting)] {
        assert!(away.translation.x < 0.7 && away.translation.z.abs() < 1e-5, "{:?}", away.translation);
    }
    // Laid on its back on the floor, whichever way it faced: its front is up.
    let front = open_start(SceneMode::Strata, &resting).rotation * Vector3::unit_z();
    assert!((front - Vector3::unit_y()).magnitude() < 1e-5, "{front:?}");
}
