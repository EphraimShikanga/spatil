use super::*;
use cgmath::{Deg, Rotation3};

use crate::camera::lens_for;

const FOVY: f32 = 45.0;
const UNIT: f32 = 1.0 / 1000.0;
const MAIN: [f32; 4] = [0.0, 0.0, 1920.0, 1080.0];

fn screen(rect: [f32; 4]) -> Screen {
    Screen::new(lens_for(FOVY, MAIN, rect), rect[3])
}

fn window(centre: [f32; 3], yaw: f32, px: [f32; 2]) -> Window {
    Window {
        centre: centre.into(),
        rotation: Quaternion::from_angle_y(Deg(yaw)),
        size: [px[0] * UNIT, px[1] * UNIT],
        pixel: UNIT,
    }
}

/// The window's centre as the body sees it: right, up, ahead.
fn seen(pose: &Pose, point: Vector3<f32>) -> [f32; 3] {
    let v = point - pose.position;
    let a = pose.axes();
    [v.dot(a.x), v.dot(a.y), -v.dot(a.z)]
}

fn assert_squarely_in_front(w: &Window, s: &Screen, pose: &Pose) {
    assert!((pose.forward() + w.normal()).magnitude() < 1e-4, "looks along the normal: {pose:?}");
    assert!(!w.seen_from_behind(pose.position));
    let [x, y, d] = seen(pose, w.centre);
    assert!((x / d - s.centre[0]).abs() < 1e-4 && (y / d - s.centre[1]).abs() < 1e-4, "on the screen's middle");
}

#[test]
fn you_land_squarely_whichever_way_a_window_faces() {
    let s = screen(MAIN);
    for yaw in [0.0, 45.0, 90.0, 180.0, -135.0] {
        let w = window([3.0, 0.5, -2.0], yaw, [800.0, 600.0]);
        let landing = land(&w, &[s], 0, Family::Open);
        assert_squarely_in_front(&w, &s, &landing.pose);
        assert!((w.drawn_scale(&landing.pose, &s) - 1.0).abs() < 1e-4, "one window pixel is one screen pixel");
    }
}

#[test]
fn it_lands_on_either_of_two_monitors() {
    let screens = [screen(MAIN), screen([1920.0, 200.0, 1280.0, 720.0])];
    let w = window([0.0, 0.0, 0.0], 30.0, [800.0, 600.0]);
    for on in 0..2 {
        let landing = land(&w, &screens, on, Family::Open);
        assert_eq!(landing.screen, on);
        assert_squarely_in_front(&w, &screens[on], &landing.pose);
        assert!((w.drawn_scale(&landing.pose, &screens[on]) - 1.0).abs() < 1e-4);
    }
}

#[test]
fn a_window_bigger_than_the_monitor_is_seen_whole() {
    let s = screen(MAIN);
    for px in [[3840.0, 1080.0], [1000.0, 2160.0]] {
        let w = window([0.0, 0.0, 0.0], 0.0, px);
        let landing = land(&w, &[s], 0, Family::Open);
        assert_squarely_in_front(&w, &s, &landing.pose);
        assert!((w.drawn_scale(&landing.pose, &s) - 0.5).abs() < 1e-4);
    }
}

#[test]
fn a_leaning_window_is_faced_along_its_own_normal() {
    let s = screen(MAIN);
    let mut w = window([1.0, 1.0, 1.0], 0.0, [800.0, 600.0]);
    w.rotation = Quaternion::from_angle_y(Deg(70.0)) * Quaternion::from_angle_x(Deg(-40.0));
    assert_squarely_in_front(&w, &s, &land(&w, &[s], 0, Family::Open).pose);
}

#[test]
fn a_standing_window_as_tall_as_the_monitor_is_level_with_your_eye() {
    let family = Family::ground(-0.6, 1.08);
    let standing = -0.6 + crate::body::FLOOR_GAP + 0.54;
    let w = window([0.0, standing, 0.0], 0.0, [1920.0, 1080.0]);
    let landing = land(&w, &[screen(MAIN)], 0, family);
    assert!((landing.pose.position.y - family.eye_height()).abs() < 1e-5);
}

#[test]
fn a_high_window_raises_you() {
    let family = Family::ground(-0.6, 1.08);
    let w = window([0.0, 4.0, 0.0], 0.0, [800.0, 600.0]);
    let landing = land(&w, &[screen(MAIN)], 0, family);
    assert!((landing.pose.position.y - 4.0).abs() < 1e-5);
}

#[test]
fn a_ground_window_that_would_bury_you_lands_on_the_lowest_monitor() {
    let family = Family::ground(-0.6, 1.08);
    let screens = [screen(MAIN), screen([0.0, -1080.0, 1920.0, 1080.0])];
    let low = window([0.0, -0.2, 0.0], 0.0, [800.0, 600.0]);
    let landing = land(&low, &screens, 1, family);
    assert_eq!(landing.screen, 0);
    assert_squarely_in_front(&low, &screens[0], &landing.pose);
    // High enough, it lands above as asked; in the open there's no floor to be under.
    let high = window([0.0, 2.0, 0.0], 0.0, [800.0, 600.0]);
    assert_eq!(land(&high, &screens, 1, family).screen, 1);
    assert_eq!(land(&low, &screens, 1, Family::Open).screen, 1);
}

#[test]
fn your_eye_never_lands_under_the_floor() {
    let family = Family::ground(-0.6, 1.08);
    let sunk = window([0.0, -1.5, 0.0], 0.0, [300.0, 100.0]);
    let landing = land(&sunk, &[screen(MAIN)], 0, family);
    assert!(landing.pose.position.y >= -0.6 + EYE_CLEARANCE - 1e-6);
}

#[test]
fn a_window_under_60_percent_or_from_behind_is_not_readable() {
    let s = screen(MAIN);
    let w = window([0.0, 0.0, 0.0], 0.0, [800.0, 600.0]);
    let near = land(&w, &[s], 0, Family::Open).pose;
    let at = |times: f32| Pose { position: near.position * times, ..near };
    assert!(w.readable(&near, &s));
    assert!(w.readable(&at(1.0 / 0.61), &s));
    assert!(!w.readable(&at(1.0 / 0.59), &s));
    let behind = Pose::new(-near.position, std::f32::consts::PI, 0.0);
    assert!((w.drawn_scale(&behind, &s) - 1.0).abs() < 1e-4 && !w.readable(&behind, &s));
}

#[test]
fn a_window_is_solid_where_you_read_it_and_gone_where_you_walk_through_it() {
    let s = screen(MAIN);
    for px in [[320.0, 240.0], [800.0, 600.0], [4000.0, 3000.0]] {
        let w = window([1.0, 0.0, -1.0], 30.0, px);
        let sharp = w.pixel / s.pixel;
        let at = |k: f32| w.solidity(w.centre + w.normal() * sharp * k, &s);
        assert_eq!(at(1.0), 1.0);
        assert_eq!(at(0.51), 1.0);
        assert!(at(0.4) < 1.0 && at(0.4) > at(0.3), "it goes gradually");
        assert_eq!(at(0.1), 0.0);
        assert_eq!(at(-0.1), 0.0, "and from the other side");
        assert_eq!(at(-1.0), 1.0);
        let corner = w.centre + w.right() * (w.size[0] / 2.0) + w.normal() * sharp * 0.1;
        assert_eq!(w.solidity(corner, &s), 0.0, "the nearest part of it counts");
        assert_eq!(w.solidity(corner + w.right() * sharp, &s), 1.0, "beside it, it stays");
    }
}

#[test]
fn a_smaller_monitor_reads_from_closer_and_still_sees_it_solid() {
    let small = Screen::new(crate::camera::lens_for(FOVY, [0.0, 0.0, 800.0, 400.0], [0.0, 0.0, 800.0, 400.0]), 400.0);
    let w = window([0.0; 3], 0.0, [600.0, 300.0]);
    let landing = land(&w, &[small], 0, Family::Open);
    assert_eq!(w.solidity(landing.pose.position, &small), 1.0);
}

#[test]
fn a_drawn_quad_is_the_window_it_draws() {
    let w = window([1.0, 2.0, 3.0], -50.0, [800.0, 600.0]);
    let model = Matrix4::from_translation(w.centre) * Matrix4::from(w.rotation) * Matrix4::from_nonuniform_scale(w.size[0], w.size[1], 1.0);
    let drawn = Window::drawn(&model, 800);
    assert!((drawn.normal() - w.normal()).magnitude() < 1e-5 && (drawn.right() - w.right()).magnitude() < 1e-5);
    assert!((drawn.size[0] - w.size[0]).abs() < 1e-5 && (drawn.size[1] - w.size[1]).abs() < 1e-5);
    assert!((drawn.pixel - UNIT).abs() < 1e-8);
}

#[test]
fn a_window_already_whole_on_a_screen_is_known_there_and_only_there() {
    let screens = [screen(MAIN), screen([0.0, -1080.0, 1920.0, 1080.0])];
    let w = window([3.0, 0.5, -2.0], 30.0, [800.0, 600.0]);
    for on in 0..2 {
        let pose = land(&w, &screens, on, Family::Open).pose;
        assert!(w.fills_its_part(&pose, &screens[on]));
        assert!(!w.fills_its_part(&pose, &screens[1 - on]));
        assert!(!w.fills_its_part(&Pose { heading: pose.heading + 0.1, ..pose }, &screens[on]));
    }
}

#[test]
fn a_window_brought_to_you_is_sharp_and_in_front() {
    let s = screen(MAIN);
    let pose = Pose::new(Vector3::new(1.0, 0.0, 2.0), 0.6, 0.0);
    for family in [Family::Open, Family::ground(-0.6, 1.08)] {
        let w = ahead_of(&pose, [0.8, 0.6], UNIT, &s, family);
        assert!((w.drawn_scale(&pose, &s) - 1.0).abs() < 1e-4);
        assert!((w.normal() + pose.forward()).magnitude() < 1e-4);
    }
}
