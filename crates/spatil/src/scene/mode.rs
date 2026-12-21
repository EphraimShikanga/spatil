use cgmath::{
    Deg, EuclideanSpace, InnerSpace, Matrix3, One, Point3, Quaternion, Rotation3, Vector3,
};
use spatil_config::{SceneGraph, SceneMode};

use crate::renderer::pipeline::Camera;
use crate::scene::components::Transform;
use crate::scene::systems::{aether_window_placement, strata_window_placement};

// Baseline Aether camera distance for the static framing path; the per-frame
// path uses the configured distance.
const AETHER_CAMERA_DISTANCE: f32 = 2.5;

pub struct CameraFraming {
    pub distance: f32,
    pub elevation: f32,
    pub orbit: f32,
    pub target: Vector3<f32>,
    /// The height the eye stays above (Strata's floor plus a margin), if any.
    pub floor: Option<f32>,
}

/// The lowest elevation (degrees) at which an eye `distance` from a target at `target_y`
/// stays at or above `floor_y`.
pub fn min_elevation(target_y: f32, distance: f32, floor_y: f32) -> f32 {
    let sin = ((floor_y - target_y) / distance.max(1e-4)).clamp(-1.0, 0.996);
    sin.asin().to_degrees()
}

pub fn frame_camera(mode: SceneMode, camera: &mut Camera, framing: &CameraFraming) {
    let target = Point3::from_vec(framing.target);
    match mode {
        SceneMode::Strata => {
            let lowest = framing.floor.map_or(-90.0, |f| min_elevation(framing.target.y, framing.distance, f));
            let elev = framing.elevation.max(lowest).to_radians();
            let orbit = framing.orbit.to_radians();
            let d = framing.distance;
            camera.eye = target
                + Vector3::new(
                    d * orbit.sin() * elev.cos(),
                    d * elev.sin(),
                    d * orbit.cos() * elev.cos(),
                );
        }
        SceneMode::Aether => {
            camera.eye = target + Vector3::new(0.0, 0.0, AETHER_CAMERA_DISTANCE);
        }
    }
    camera.target = target;
    camera.up = Vector3::unit_y();
}

pub struct AetherView {
    pub distance: f32,
    pub pointer_ndc: [f32; 2],
    pub parallax_strength: f32,
    pub target: Vector3<f32>,
    pub orbit: f32,
    pub elevation: f32,
}

pub fn frame_aether(camera: &mut Camera, view: &AetherView) {
    let target = Point3::from_vec(view.target);
    let elev = view.elevation.to_radians();
    let orbit = view.orbit.to_radians();
    let d = view.distance;
    // Parallax shifts the eye in the camera's own plane, so it survives an orbit.
    let forward = Vector3::new(
        -orbit.sin() * elev.cos(),
        -elev.sin(),
        -orbit.cos() * elev.cos(),
    );
    let right = forward.cross(Vector3::unit_y()).normalize();
    let up = right.cross(forward);
    let px = view.pointer_ndc[0] * view.parallax_strength;
    let py = view.pointer_ndc[1] * view.parallax_strength;

    camera.eye = target - forward * d + right * px + up * py;
    camera.target = target;
    camera.up = Vector3::unit_y();
}

pub fn billboard_rotation(eye: Point3<f32>, target: Point3<f32>) -> Quaternion<f32> {
    let back = eye - target;
    if back.magnitude2() < 1e-8 {
        return Quaternion::one();
    }
    let back = back.normalize();
    let mut right = Vector3::unit_y().cross(back);
    if right.magnitude2() < 1e-8 {
        // Looking straight down the world up-axis: the cross product degenerates,
        // so pick a perpendicular deterministically.
        right = Vector3::unit_x();
    }
    let right = right.normalize();
    let up = back.cross(right);
    Quaternion::from(Matrix3::from_cols(right, up, back))
}

pub fn fit_distance(fovy_degrees: f32, height: f32, fill: f32) -> f32 {
    let half_fov = (fovy_degrees * 0.5).to_radians();
    height / (2.0 * fill.clamp(0.05, 1.0) * half_fov.tan())
}

pub fn default_transform(
    mode: SceneMode,
    window_id: u32,
    scene: &SceneGraph,
    facing: Quaternion<f32>,
) -> Transform {
    match mode {
        SceneMode::Strata => {
            let strata = &scene.strata;
            let base = Vector3::new(0.0, strata.window_base_y, strata.window_base_z);
            Transform {
                translation: base + strata_window_placement(window_id),
                // Post-multiplied: the recline happens in the window's own space, so
                // it leans away from the camera rather than from world -Z.
                rotation: facing * Quaternion::from_angle_x(Deg(-strata.window_pitch)),
                ..Transform::default()
            }
        }
        SceneMode::Aether => Transform {
            translation: aether_window_placement(window_id, scene.aether.z_layer_gap),
            rotation: facing,
            ..Transform::default()
        },
    }
}

#[cfg(test)]
#[path = "../tests/scene/mode.rs"]
mod tests;
