use cgmath::{Matrix4, Point3, Vector3};

use super::*;
use crate::renderer::pipeline::Camera;

fn camera() -> Camera {
    let mut camera = Camera::new(16.0 / 9.0);
    camera.eye = Point3::new(0.0, 0.0, 10.0);
    camera.target = Point3::new(0.0, 0.0, 0.0);
    camera.up = Vector3::unit_y();
    camera
}

/// A 2×1 window at `at`, facing the camera.
fn window(at: [f32; 3]) -> Matrix4<f32> {
    Matrix4::from_translation(Vector3::new(at[0], at[1], at[2])) * Matrix4::from_nonuniform_scale(2.0, 1.0, 1.0)
}

fn visible() -> Facts {
    Facts { alive: true, mapped: true, in_view: true, ..Facts::default() }
}

#[test]
fn a_window_in_front_is_in_view() {
    assert!(quad_in_view(window([0.0, 0.0, 0.0]), camera().build_view_projection_matrix()));
}

#[test]
fn a_window_off_to_the_side_is_not() {
    assert!(!quad_in_view(window([60.0, 0.0, 0.0]), camera().build_view_projection_matrix()));
}

#[test]
fn a_window_behind_the_camera_is_not() {
    assert!(!quad_in_view(window([0.0, 0.0, 20.0]), camera().build_view_projection_matrix()));
}

#[test]
fn a_window_half_off_the_edge_still_is() {
    let vp = camera().build_view_projection_matrix();
    // Find the screen's edge at z = 0, then straddle it.
    let mut x = 0.0;
    while quad_in_view(Matrix4::from_translation(Vector3::new(x, 0.0, 0.0)) * Matrix4::from_scale(0.01), vp) {
        x += 0.05;
    }
    assert!(quad_in_view(window([x, 0.0, 0.0]), vp));
    assert!(!quad_in_view(window([x + 1.2, 0.0, 0.0]), vp));
}

#[test]
fn a_window_through_the_near_plane_keeps_its_front_part() {
    let vp = camera().build_view_projection_matrix();
    let leaning = Matrix4::from_translation(Vector3::new(0.0, 0.0, 9.0))
        * Matrix4::from_angle_x(cgmath::Deg(90.0))
        * Matrix4::from_nonuniform_scale(2.0, 8.0, 1.0);
    assert!(quad_in_view(leaning, vp));
}

#[test]
fn turning_the_camera_away_ends_it() {
    let mut camera = camera();
    let model = window([0.0, 0.0, 0.0]);
    assert!(quad_in_view(model, camera.build_view_projection_matrix()));
    camera.target = Point3::new(0.0, 0.0, 20.0);
    assert!(!quad_in_view(model, camera.build_view_projection_matrix()));
    camera.target = Point3::new(0.0, 0.0, 0.0);
    assert!(quad_in_view(model, camera.build_view_projection_matrix()));
}

#[test]
fn visible_counts() {
    assert_eq!(verdict(&visible()), Why::Visible);
}

#[test]
fn out_of_the_frustum_does_not() {
    assert_eq!(verdict(&Facts { in_view: false, ..visible() }), Why::OutOfView);
}

#[test]
fn minimized_does_not() {
    assert_eq!(verdict(&Facts { minimized: true, ..visible() }), Why::Minimized);
}

#[test]
fn behind_another_familys_modal_window_does_not() {
    assert_eq!(verdict(&Facts { hidden_by: Some(7), ..visible() }), Why::Behind(7));
}

#[test]
fn locked_never_counts() {
    assert_eq!(verdict(&Facts { locked: true, ..visible() }), Why::Locked);
}

#[test]
fn unmapped_and_gone_do_not() {
    assert_eq!(verdict(&Facts { mapped: false, ..visible() }), Why::Unmapped);
    assert_eq!(verdict(&Facts { alive: false, ..visible() }), Why::Gone);
}
