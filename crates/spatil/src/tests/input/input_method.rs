use super::*;
use crate::input::constraints::surface_to_screen;
use cgmath::{Deg, Matrix4, Point3, Quaternion, Rotation3, Vector3};

const SCREEN: (f32, f32) = (1920.0, 1080.0);
const POPUP: (f32, f32) = (300.0, 120.0);

#[test]
fn the_candidates_open_under_the_caret() {
    assert_eq!(place_ime_popup([500.0, 400.0, 2.0, 20.0], POPUP, SCREEN), (500.0, 420.0));
}

#[test]
fn at_the_bottom_edge_they_flip_above() {
    assert_eq!(place_ime_popup([500.0, 1000.0, 2.0, 20.0], POPUP, SCREEN), (500.0, 880.0));
    // No room either way: stay below, pulled back onto the screen.
    assert_eq!(place_ime_popup([500.0, 60.0, 2.0, 1000.0], POPUP, SCREEN), (500.0, 960.0));
}

#[test]
fn at_the_side_edges_they_slide_back_on() {
    assert_eq!(place_ime_popup([1800.0, 400.0, 2.0, 20.0], POPUP, SCREEN), (1620.0, 420.0));
    assert_eq!(place_ime_popup([-40.0, 400.0, 2.0, 20.0], POPUP, SCREEN).0, 0.0);
}

fn projected_caret(model: Matrix4<f32>, vp: Matrix4<f32>, y: f64) -> [f32; 4] {
    let screen = (SCREEN.0 as f64, SCREEN.1 as f64);
    let corners: Vec<Point<f64, Logical>> = [(100.0, y), (102.0, y), (100.0, y + 20.0), (102.0, y + 20.0)]
        .into_iter()
        .map(|c| surface_to_screen(model, vp, (800.0, 600.0), screen, c.into()).unwrap())
        .collect();
    bounding_box(&corners).unwrap()
}

#[test]
fn a_reclined_windows_caret_keeps_the_candidates_clear_of_it() {
    let view = Matrix4::look_at_rh(Point3::new(0.0, 1.2, 2.5), Point3::new(0.0, 0.0, 0.0), Vector3::unit_y());
    let vp = cgmath::perspective(Deg(45.0), 16.0 / 9.0, 0.1, 100.0) * view;
    let model = Matrix4::from(Quaternion::from_angle_x(Deg(-45.0))) * Matrix4::from_nonuniform_scale(0.8, 0.6, 1.0);
    let far = projected_caret(model, vp, 200.0);
    let (left, top) = place_ime_popup(far, POPUP, SCREEN);
    assert!(top >= far[1] + far[3] - 1e-3, "{top} must clear the caret {far:?}");
    assert!((left - far[0]).abs() < 1e-3);
    // The lower edge of a reclined window is nearer the camera, so its caret is taller.
    let near = projected_caret(model, vp, 560.0);
    assert!(near[3] > far[3], "{near:?} vs {far:?}");
}
