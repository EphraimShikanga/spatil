use super::*;
use cgmath::{Deg, Quaternion, Rotation3};

fn window(yaw: f32) -> Window {
    Window { centre: Vector3::new(1.0, 0.2, -3.0), rotation: Quaternion::from_angle_y(Deg(yaw)), size: [1.6, 0.9], pixel: 0.001 }
}

fn front(w: &Window) -> Pose {
    let mut pose = Pose::facing(-w.normal(), Vector3::unit_y());
    pose.position = w.centre + w.normal() * 1.3;
    pose
}

fn poses(mut trip: Trip) -> Vec<Pose> {
    let mut all = vec![trip.pose()];
    while !trip.done() {
        trip.advance(0.004);
        all.push(trip.pose());
    }
    all
}

#[test]
fn every_flight_takes_the_same_time_under_half_a_second() {
    let ends = [Vector3::new(0.0, 0.0, -1.0), Vector3::new(0.0, 0.0, -90.0)];
    for end in ends {
        let from = Pose::new(Vector3::zero(), 0.0, 0.0);
        let to = Pose::new(end, 1.0, 0.0);
        let path = poses(Trip::fly(from, to, Speed::ZERO, None, FLIGHT_S));
        assert_eq!(path[0], from);
        assert_eq!(*path.last().unwrap(), to);
    }
    const { assert!(FLIGHT_S < 0.5 && FADE_S < 0.5) };
}

#[test]
fn from_behind_you_go_around_the_window() {
    for yaw in [0.0, 60.0, 200.0] {
        let w = window(yaw);
        // Straight behind, up against its back, and off to each side.
        for (x, z) in [(0.0, -2.0), (0.0, -0.01), (0.5, -1.0), (-0.7, -0.2)] {
            let mut from = Pose::facing(w.normal(), Vector3::unit_y());
            from.position = w.centre + w.right() * x + w.normal() * z;
            let path = poses(Trip::fly(from, front(&w), Speed::ZERO, Some(&w), FLIGHT_S));
            for pair in path.windows(2) {
                let depth = |p: &Pose| (p.position - w.centre).dot(w.normal());
                if depth(&pair[0]) < 0.0 && depth(&pair[1]) >= 0.0 {
                    let aside = (pair[1].position - w.centre).dot(w.right()).abs();
                    assert!(aside > w.size[0] / 2.0, "went through at {aside} (yaw {yaw}, from {x}, {z})");
                }
            }
            let largest = path.windows(2).map(|p| (p[1].position - p[0].position).magnitude()).fold(0.0, f32::max);
            assert!(largest < 0.15, "a jump of {largest}");
        }
    }
}

#[test]
fn going_around_keeps_the_window_in_view() {
    let w = window(0.0);
    for x in [-0.4, 0.4] {
        let mut from = Pose::facing(w.normal(), Vector3::unit_y());
        from.position = w.centre + Vector3::new(x, 0.0, -1.5);
        let path = poses(Trip::fly(from, front(&w), Speed::ZERO, Some(&w), FLIGHT_S));
        let halfway = &path[path.len() / 2];
        let to = (w.centre - halfway.position).normalize();
        assert!(halfway.forward().dot(to) > 0.5, "looks away from it: {halfway:?}");
    }
}

#[test]
fn a_window_you_can_pass_is_flown_past_straight() {
    let w = window(0.0);
    let mut from = Pose::new(w.centre + Vector3::new(6.0, 0.0, -0.5), 0.0, 0.0);
    from.heading = 1.0;
    let trip = Trip::fly(from, front(&w), Speed::ZERO, Some(&w), FLIGHT_S);
    assert!(trip.beside.is_none());
}

#[test]
fn the_speed_you_had_is_carried_into_a_new_flight() {
    let from = Pose::new(Vector3::zero(), 0.0, 0.0);
    let to = Pose::new(Vector3::new(4.0, 0.0, 0.0), 0.0, 0.0);
    let speed = Speed { position: Vector3::new(0.0, 0.0, -3.0), ..Speed::ZERO };
    let mut trip = Trip::fly(from, to, speed, None, FLIGHT_S);
    trip.advance(0.001);
    let started = trip.pose().position / 0.001;
    assert!((started.z + 3.0).abs() < 0.1, "{started:?}");
}

#[test]
fn an_old_flights_speed_never_flings_you_past_a_near_target() {
    let from = Pose::new(Vector3::zero(), 0.0, 0.0);
    let to = Pose::new(Vector3::new(1.0, 0.0, 0.0), 0.0, 0.0);
    let speed = Speed { position: Vector3::new(0.0, 0.0, -200.0), ..Speed::ZERO };
    for pose in poses(Trip::fly(from, to, speed, None, FLIGHT_S)) {
        assert!(pose.position.z.abs() < 0.3, "{pose:?}");
    }
}

#[test]
fn a_fade_moves_you_only_while_nothing_shows() {
    let from = Pose::new(Vector3::zero(), 0.0, 0.0);
    let to = Pose::new(Vector3::new(4.0, 0.0, 0.0), 1.0, 0.0);
    let mut trip = Trip::fade(from, to, 0.0);
    let mut last = trip.pose();
    while !trip.done() {
        trip.advance(0.002);
        if trip.pose() != last {
            assert!(trip.veil() > 0.97, "moved at {}", trip.veil());
        }
        last = trip.pose();
    }
    assert_eq!(last, to);
    assert_eq!(trip.veil(), 0.0);
    assert!((Trip::fade(from, to, 0.6).veil() - 0.6).abs() < 1e-5, "a new fade starts as dark as the old");
}
