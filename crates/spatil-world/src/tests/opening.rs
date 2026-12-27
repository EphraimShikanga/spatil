use super::*;
use cgmath::{Deg, Rotation3};

use crate::camera::lens_for;
use crate::landing::land;

const MAIN: [f32; 4] = [0.0, 0.0, 1920.0, 1080.0];
const FLOOR: f32 = -0.6;
const NEW: Opening = Opening { size: [0.8, 0.6], pixel: 0.001 };

fn screen(rect: [f32; 4]) -> Screen {
    Screen::new(lens_for(45.0, MAIN, rect), rect[3])
}

fn ground() -> Family {
    Family::ground(FLOOR, 1.08)
}

fn window(centre: [f32; 3], yaw: f32, size: [f32; 2]) -> Window {
    Window { centre: centre.into(), rotation: Quaternion::from_angle_y(Deg(yaw)), size, pixel: 0.001 }
}

fn foot(w: &Window) -> f32 {
    w.centre.y - w.size[1] / 2.0
}

#[test]
fn it_opens_right_of_the_window_you_are_at_and_in_line_with_it() {
    for yaw in [0.0, 40.0, 180.0] {
        let at = window([1.0, 0.0, -2.0], yaw, [1.2, 0.9]);
        let new = NEW.beside(&at, &[at], &screen(MAIN), Family::Open);
        let to = new.centre - at.centre;
        assert!((to.dot(at.right()) - (0.6 + GAP + 0.4)).abs() < 1e-4, "its edge a gap from the other's");
        assert!(to.dot(at.normal()).abs() < 1e-4 && to.dot(at.up()).abs() < 1e-4, "in line");
        assert!((new.normal() - at.normal()).magnitude() < 1e-4, "facing the same way");
    }
}

#[test]
fn it_goes_past_windows_already_there() {
    let at = window([0.0, 0.0, 0.0], 0.0, [0.8, 0.6]);
    let next = NEW.beside(&at, &[at], &screen(MAIN), Family::Open);
    let third = NEW.beside(&at, &[at, next], &screen(MAIN), Family::Open);
    assert!((third.centre.x - next.centre.x - 0.8 - GAP).abs() < 1e-4);
    let turned = window([next.centre.x + 0.1, 0.0, 0.05], 35.0, [1.0, 0.6]);
    let after = NEW.beside(&at, &[at, turned], &screen(MAIN), Family::Open);
    assert!(after.centre.x > turned.centre.x + 0.4 + 0.4);
}

#[test]
fn a_window_between_you_and_the_spot_is_in_the_way_and_one_far_off_or_overhead_is_not() {
    let at = window([0.0, 0.0, 0.0], 0.0, [0.8, 0.6]);
    let plain = NEW.beside(&at, &[at], &screen(MAIN), Family::Open);
    let x = plain.centre.x;
    let elsewhere = [window([x, 0.0, 5.0], 0.0, [0.8, 0.6]), window([x, 0.0, -1.0], 0.0, [0.8, 0.6]), window([x, 1.0, 0.0], 0.0, [0.8, 0.6])];
    assert_eq!(NEW.beside(&at, &elsewhere, &screen(MAIN), Family::Open), plain);
    let nearer = window([x, 0.0, 0.6], 0.0, [0.8, 0.6]);
    assert!(NEW.beside(&at, &[nearer], &screen(MAIN), Family::Open).centre.x > x + 0.8);
}

#[test]
fn on_the_ground_it_stands_upright_on_the_floor() {
    let mut at = window([0.0, 1.8, 0.0], 30.0, [1.0, 0.6]);
    at.rotation = at.rotation * Quaternion::from_angle_x(Deg(-50.0));
    let new = NEW.beside(&at, &[at], &screen(MAIN), ground());
    assert!((foot(&new) - FLOOR - FLOOR_GAP).abs() < 1e-5);
    assert!((new.up() - Vector3::unit_y()).magnitude() < 1e-4);
    assert!((new.normal() - Quaternion::from_angle_y(Deg(30.0)) * Vector3::unit_z()).magnitude() < 1e-3);
}

#[test]
fn in_the_open_it_opens_where_landing_moves_you_least() {
    let screens = [screen(MAIN), screen([1920.0, 0.0, 1920.0, 1080.0])];
    for on in 0..2 {
        let tall = Opening { size: [1.2, 1.08], pixel: 0.001 };
        let pose = Pose::new(Vector3::new(2.0, ground().eye_height(), 3.0), 0.7, 0.4);
        let new = tall.in_front(&pose, &[], &screens[on], ground());
        let landing = land(&new, &screens, on, ground());
        assert!(landing.pose.close_to(&Pose { pitch: 0.0, ..pose }), "you only level your eyes: {:?}", landing.pose);
        let flying = NEW.in_front(&pose, &[], &screens[on], Family::Open);
        assert!(land(&flying, &screens, on, Family::Open).pose.close_to(&pose), "in the open air nothing moves");
    }
}

#[test]
fn in_the_open_it_steps_aside_for_what_is_there() {
    let pose = Pose::new(Vector3::new(0.0, 0.0, 3.0), 0.0, 0.0);
    let alone = NEW.in_front(&pose, &[], &screen(MAIN), Family::Open);
    let second = NEW.in_front(&pose, &[alone], &screen(MAIN), Family::Open);
    assert!((second.centre.x - alone.centre.x - 0.8 - GAP).abs() < 1e-4);
}
