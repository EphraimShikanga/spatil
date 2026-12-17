use super::*;

#[test]
fn minimized_windows_go_last_in_the_order_they_went() {
    let windows = [(1, None), (2, Some(7)), (3, None), (4, Some(3)), (5, None)];
    assert_eq!(minimized_last(&windows), vec![1, 3, 5, 4, 2]);
    assert_eq!(minimized_last::<u32>(&[]), Vec::<u32>::new());
}

#[test]
fn a_minimized_window_sinks_along_the_view() {
    let forward = Vector3::new(0.0, -0.6, -0.8);
    let at = Vector3::new(0.5, 0.2, -0.5);
    let deep = sunk(at, forward, 6.0);
    assert!(((deep - at).magnitude() - 6.0).abs() < 1e-5);
    assert!((deep - at).normalize().dot(forward) > 0.9999);
}
use cgmath::{Deg, InnerSpace, One, Rotation3};
use smithay::utils::Rectangle;

use crate::scene::mode::fit_distance;

#[test]
fn the_maximized_distance_shows_one_buffer_pixel_per_screen_pixel() {
    let (fovy, screen_h) = (45.0f32, 1080.0f32);
    let distance = fit_distance(fovy, screen_h / WORLD_SCALE, 1.0);
    let view_height = 2.0 * distance * (fovy / 2.0).to_radians().tan();
    let pixel_on_screen = (1.0 / WORLD_SCALE) / view_height * screen_h;
    assert!((pixel_on_screen - 1.0).abs() < 1e-4, "{pixel_on_screen}");
}

#[test]
fn a_shadowed_buffer_is_shifted_so_its_frame_is_centred() {
    let target = Vector3::new(0.0, 0.0, 1.0);
    let facing = Quaternion::one();
    // No shadow: the buffer centre is the geometry centre.
    let plain = Rectangle::new((0, 0).into(), (1920, 1080).into());
    assert!((geometry_centred(target, facing, (1920, 1080), plain) - target).magnitude() < 1e-6);

    // A shadow of 10 px left/top and 30 px right/bottom puts the frame 10 px up-left of
    // the buffer centre, so the buffer goes 10 px down-right.
    let shadowed = Rectangle::new((10, 10).into(), (1920, 1080).into());
    let centre = geometry_centred(target, facing, (1960, 1120), shadowed);
    let shift = (centre - target) * WORLD_SCALE;
    assert!((shift.x - 10.0).abs() < 1e-3 && (shift.y + 10.0).abs() < 1e-3, "{shift:?}");

    // Turned windows shift along their own axes.
    let turned = Quaternion::from_angle_y(Deg(30.0));
    let centre = geometry_centred(target, turned, (1960, 1120), shadowed);
    let local = turned.conjugate() * (centre - target) * WORLD_SCALE;
    assert!((local.x - 10.0).abs() < 1e-3 && (local.y + 10.0).abs() < 1e-3, "{local:?}");
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

#[test]
fn a_maximized_window_leaves_the_orbs_band_free() {
    let zone = rect(0, 0, 1920, 1080);
    // A 56 px orb 26 px in from the top right: the band ends 26 px below it.
    let top = maximize_area(zone, Some((rect(1838, 26, 56, 56), Corner::TopRight)), 26);
    assert_eq!(top, rect(0, 108, 1920, 972));
    let bottom = maximize_area(zone, Some((rect(26, 998, 56, 56), Corner::BottomLeft)), 26);
    assert_eq!(bottom, rect(0, 0, 1920, 972));
    assert_eq!(maximize_area(zone, None, 26), zone, "no orb, the whole zone");
}

#[test]
fn a_panel_zone_comes_first_and_a_huge_orb_is_ignored() {
    let panel = rect(0, 40, 1920, 1040);
    let area = maximize_area(panel, Some((rect(1838, 66, 56, 56), Corner::TopRight)), 26);
    assert_eq!(area, rect(0, 148, 1920, 932));
    let tiny = rect(0, 0, 400, 200);
    assert_eq!(maximize_area(tiny, Some((rect(318, 26, 56, 120), Corner::TopRight)), 26), tiny);
}

#[test]
fn the_area_offset_is_from_the_screen_centre() {
    assert_eq!(area_offset(rect(0, 108, 1920, 972), (1920.0, 1080.0)), (0.0, 54.0));
    assert_eq!(area_offset(rect(0, 0, 1920, 1080), (1920.0, 1080.0)), (0.0, 0.0));
}
