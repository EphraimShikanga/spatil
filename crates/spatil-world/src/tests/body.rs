use super::*;
use cgmath::{Deg, Quaternion, Rotation3};
use std::f32::consts::PI;

const WINDOW: u32 = 7;
const DT: f32 = 1.0 / 60.0;
const STRATA: Family = Family::Ground { floor: -0.6, eye: 0.0 };

fn body() -> Body {
    Body::new(Pose::new(Vector3::new(0.0, 0.0, 3.0), 0.0, 0.0))
}

fn run(body: &mut Body, seconds: f32, family: Family) {
    for _ in 0..(seconds / DT).ceil() as u32 {
        body.tick(DT, Walk::default(), family);
    }
}

fn step(forward: f32, right: f32) -> Walk {
    Walk { forward, right, ahead: [0.0; 2] }
}

fn window(centre: [f32; 3], yaw: f32) -> Window {
    Window { centre: centre.into(), rotation: Quaternion::from_angle_y(Deg(yaw)), size: [0.8, 0.6], pixel: 0.001 }
}

fn front(w: &Window) -> Pose {
    let mut pose = Pose::facing(-w.normal(), Vector3::unit_y());
    pose.position = w.centre + w.normal() * 1.3;
    pose
}

fn near(a: Vector3<f32>, b: [f32; 3]) -> bool {
    (a - Vector3::from(b)).magnitude() < 1e-3
}

#[test]
fn the_horizon_stays_level_whatever_you_do() {
    let mut b = body();
    let w = window([2.0, 1.0, -4.0], 130.0);
    for i in 0..400 {
        match i % 7 {
            0 => b.look(0.7, 0.9),
            1 => b.look(-0.3, -1.4),
            2 => b.look_step(0.4, 0.8),
            3 => b.walk(step(0.4, -0.3), Family::Open),
            4 => b.look_at(Vector3::new(0.0, 9.0, 0.1), [0.3, -0.2], Travel::Fly),
            5 => b.land(front(&w), &w, WINDOW, Travel::Fly),
            _ => b.set_travelling(i % 2 == 0),
        }
        b.tick(DT, step(1.0, 0.5), Family::Open);
        assert!(b.pose().axes().x.y.abs() < 1e-6, "rolled: {:?}", b.pose());
        assert!(b.pose().axes().y.y > 0.0, "upside down: {:?}", b.pose());
        assert!(b.pose().pitch.abs() <= PITCH_LIMIT);
    }
}

#[test]
fn looking_right_turns_right_and_up_turns_up() {
    let mut b = body();
    b.look(0.2, 0.1);
    let f = b.pose().forward();
    assert!(f.x > 0.0 && f.y > 0.0 && f.z < 0.0, "{f:?}");
    assert!(near(b.pose().position, [0.0, 0.0, 3.0]));
}

#[test]
fn on_the_ground_you_walk_level_however_you_look() {
    for pitch in [-PITCH_LIMIT, -0.6, 0.0, 0.6, PITCH_LIMIT] {
        let mut b = Body::new(Pose::new(Vector3::zero(), PI / 2.0, pitch));
        b.walk(step(1.0, 0.0), STRATA);
        run(&mut b, 1.5, STRATA);
        assert!(near(b.pose().position, [-1.0, 0.0, 0.0]), "{pitch}: {:?}", b.pose());
    }
}

#[test]
fn in_the_open_you_fly_where_you_look() {
    let mut b = Body::new(Pose::new(Vector3::zero(), 0.0, PI / 4.0));
    b.walk(step(2f32.sqrt(), 0.0), Family::Open);
    run(&mut b, 1.5, Family::Open);
    assert!(near(b.pose().position, [0.0, 1.0, -1.0]), "{:?}", b.pose());
}

#[test]
fn forward_is_through_the_screen_you_look_through() {
    // A monitor to the right: its middle is 45 degrees off your heading.
    let mut b = Body::new(Pose::new(Vector3::zero(), 0.0, 0.0));
    b.walk(Walk { forward: 2f32.sqrt(), right: 0.0, ahead: [1.0, -0.4] }, STRATA);
    run(&mut b, 1.5, STRATA);
    assert!(near(b.pose().position, [1.0, 0.0, -1.0]), "{:?}", b.pose());
}

#[test]
fn held_keys_walk_as_far_at_any_frame_rate() {
    let walked = |hz: u32| {
        let mut b = body();
        for _ in 0..hz {
            b.tick(1.0 / hz as f32, step(2.0, 0.0), STRATA);
        }
        3.0 - b.pose().position.z
    };
    assert!((walked(30) - walked(240)).abs() < 1e-3, "{} vs {}", walked(30), walked(240));
    // Then the last stride is walked off, and you stop.
    let mut b = body();
    b.tick(1.0, step(2.0, 0.0), STRATA);
    run(&mut b, 1.0, STRATA);
    assert!(near(b.pose().position, [0.0, 0.0, 1.0]) && !b.moving(), "{:?}", b.pose());
}

#[test]
fn walking_brings_you_down_to_eye_height_and_looking_does_not() {
    let up = Pose::new(Vector3::new(0.0, 4.0, 0.0), 0.0, 0.0);
    let mut b = Body::new(up);
    b.look(0.3, 0.2);
    run(&mut b, 1.0, STRATA);
    assert_eq!(b.pose().position.y, 4.0);
    b.walk(step(0.3, 0.0), STRATA);
    let mut last = 4.0;
    for _ in 0..180 {
        b.tick(DT, Walk::default(), STRATA);
        let y = b.pose().position.y;
        assert!(y <= last + 1e-5 && last - y < 0.35, "from {last} to {y}");
        last = y;
    }
    assert_eq!(last, 0.0);
    // In the open there's nowhere to come down to.
    let mut b = Body::new(up);
    b.walk(step(0.3, 0.0), Family::Open);
    run(&mut b, 2.0, Family::Open);
    assert_eq!(b.pose().position.y, 4.0);
}

#[test]
fn landing_ends_arrived_exactly_there() {
    let mut b = body();
    let w = window([5.0, 2.0, -8.0], 40.0);
    b.land(front(&w), &w, WINDOW, Travel::Fly);
    assert_eq!(b.state(), State::Landing);
    run(&mut b, 0.5, STRATA);
    assert_eq!(b.state(), State::Arrived);
    assert!((b.pose().position - front(&w).position).magnitude() < 1e-5);
    // Landing again where you are moves nothing.
    b.land(front(&w), &w, WINDOW, Travel::Fly);
    assert_eq!(b.state(), State::Arrived);
    assert!(!b.moving());
}

#[test]
fn a_new_target_mid_trip_starts_from_where_you_are() {
    let (a, z) = (window([5.0, 0.0, -8.0], 40.0), window([-6.0, 1.0, -2.0], -120.0));
    let mut b = body();
    b.land(front(&a), &a, WINDOW, Travel::Fly);
    let mut last = *b.pose();
    let mut fastest = 0.0f32;
    for i in 0..60 {
        if i == 12 {
            b.land(front(&z), &z, WINDOW, Travel::Fly);
            assert_eq!(b.pose().position, last.position, "jumped");
        }
        b.tick(DT, Walk::default(), Family::Open);
        fastest = fastest.max((b.pose().position - last.position).magnitude());
        last = *b.pose();
    }
    assert!(fastest < 1.5, "a jump of {fastest}");
    assert!((last.position - front(&z).position).magnitude() < 1e-4);
    assert_eq!(b.place(), Place { pose: last, window: Some(WINDOW) });
}

#[test]
fn walking_off_ends_a_trip_where_you_are() {
    let w = window([5.0, 0.0, -8.0], 40.0);
    let mut b = body();
    b.land(front(&w), &w, WINDOW, Travel::Fly);
    run(&mut b, 0.2, Family::Open);
    let here = b.pose().position;
    b.set_travelling(true);
    assert_eq!((b.pose().position, b.state()), (here, State::Travelling));
    run(&mut b, 1.0, Family::Open);
    assert_eq!(b.pose().position, here);
    b.set_travelling(false);
    assert_eq!(b.state(), State::Standing);
}

#[test]
fn a_fade_retargeted_after_the_move_darkens_again_from_there() {
    let (a, z) = (window([5.0, 0.0, -8.0], 40.0), window([-6.0, 1.0, -2.0], -120.0));
    let mut b = body();
    b.land(front(&a), &a, WINDOW, Travel::Fade);
    b.tick(0.2, Walk::default(), Family::Open);
    let (veil, here) = (b.veil(), *b.pose());
    assert!(veil > 0.0 && veil < 1.0);
    b.land(front(&z), &z, WINDOW, Travel::Fade);
    assert!((b.veil() - veil).abs() < 1e-5);
    assert_eq!(b.pose().position, here.position);
    run(&mut b, 0.4, Family::Open);
    assert_eq!((b.veil(), b.state()), (0.0, State::Arrived));
}

#[test]
fn looking_at_a_point_turns_without_a_step() {
    for ahead in [[0.0, 0.0], [0.9, -0.5]] {
        for point in [[4.0, 1.0, 3.0], [-2.0, -1.0, 6.0], [0.5, 0.0, -9.0]] {
            let mut b = body();
            b.look_at(point.into(), ahead, Travel::Fly);
            run(&mut b, 0.5, STRATA);
            assert!(near(b.pose().position, [0.0, 0.0, 3.0]));
            let to = (Vector3::from(point) - b.pose().position).normalize();
            let through = b.pose().through(ahead).normalize();
            assert!((to - through).magnitude() < 1e-3, "{point:?} through {ahead:?}: {through:?}");
        }
    }
}

#[test]
fn resetting_levels_you_at_eye_height_where_you_stand() {
    let family = Family::Ground { floor: -0.6, eye: 0.25 };
    let mut b = Body::new(Pose::new(Vector3::new(7.0, 5.0, -3.0), 1.0, 0.8));
    b.reset(family, Travel::Fly);
    run(&mut b, 0.5, family);
    assert!(near(b.pose().position, [7.0, 0.25, -3.0]));
    assert!((b.pose().heading - 1.0).abs() < 1e-5 && b.pose().pitch == 0.0);
    assert_eq!(b.state(), State::Standing);
}

#[test]
fn eye_height_is_the_middle_of_a_standing_window_as_tall_as_the_monitor() {
    assert!((Family::ground(-0.6, 1.08).eye_height() - (-0.6 + FLOOR_GAP + 0.54)).abs() < 1e-6);
}

#[test]
fn the_camera_looks_from_your_eye_at_working_distance() {
    let pose = Pose::new(Vector3::new(1.0, 2.0, 3.0), 0.4, -0.3);
    let mut camera = Camera::new(1.6);
    pose.aim(&mut camera, 1.3);
    assert_eq!(camera.eye.to_vec(), pose.position);
    assert!((camera.forward() - pose.forward()).magnitude() < 1e-5);
    assert!(((camera.target - camera.eye).magnitude() - 1.3).abs() < 1e-5);
}

#[test]
fn you_go_up_a_floor_and_leave_the_window_you_were_at() {
    let upstairs = Family::Ground { floor: -0.6, eye: 1.06 };
    let mut b = Body::new(Pose::new(Vector3::new(0.0, -0.02, 3.0), 0.0, 0.0));
    b.stand_at(Place { window: Some(4), ..b.place() });
    b.rise(1.08, upstairs);
    run(&mut b, 3.0, upstairs);
    assert!(near(b.pose().position, [0.0, 1.06, 3.0]), "{:?}", b.pose().position);
    assert_eq!((b.state(), b.place().window), (State::Standing, None));

    let mut b = Body::new(Pose::new(Vector3::zero(), 0.0, 0.0));
    b.rise(1.08, Family::Open);
    run(&mut b, 1.5, Family::Open);
    assert!(near(b.pose().position, [0.0, 1.08, 0.0]), "{:?}", b.pose().position);
}

#[test]
fn a_flight_takes_as_long_as_it_was_told_from_then_on() {
    let mut body = Body::new(Pose::new(Vector3::zero(), 0.0, 0.0));
    body.set_flight(1.0);
    body.stand_at(Place { pose: Pose::new(Vector3::unit_x(), 0.0, 0.0), window: None });
    body.go(Place { pose: Pose::new(Vector3::unit_x() * 5.0, 0.0, 0.0), window: None }, Travel::Fly);
    let family = Family::Open;
    (0..9).for_each(|_| body.tick(0.1, Walk::default(), family));
    assert!(body.moving());
    (0..2).for_each(|_| body.tick(0.1, Walk::default(), family));
    assert!(!body.moving());
}
