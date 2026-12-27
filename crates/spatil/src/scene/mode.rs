use cgmath::{Deg, Quaternion, Rotation3, Vector3};
use spatil_config::{SceneGraph, SceneMode};
use spatil_world::placement::{aether_window_placement, strata_window_placement};

use crate::scene::components::Transform;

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
