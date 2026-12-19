use cgmath::{EuclideanSpace, Vector3};
use spatil_config::SceneMode;

use super::WgpuState;
use super::pipeline::Camera;
use crate::scene::mode::{self, AetherView};

pub const IDLE_STEP_BACK: f32 = 0.04;

impl WgpuState {
    pub(super) fn frame_for(&self, camera: &mut Camera, mode: SceneMode) {
        let parallax = if self.parallax_frozen { 0.0 } else { self.aether.parallax() };
        // Idle: the world steps back 4% along the view, then returns to the exact pose.
        let step_back = 1.0 + IDLE_STEP_BACK * self.idle_dim.clamp(0.0, 1.0);
        self.frame_with(camera, mode, parallax, step_back);
    }

    fn frame_with(&self, camera: &mut Camera, mode: SceneMode, parallax: f32, step_back: f32) {
        let (yaw, pitch, pan, zoom) = self.camera_controller.smoothed();
        let zoom = zoom * step_back;
        match mode {
            SceneMode::Strata => {
                let mut framing = self.strata.camera_framing();
                framing.distance *= zoom;
                framing.orbit += yaw;
                framing.elevation += pitch;
                framing.target = pan;
                mode::frame_camera(SceneMode::Strata, camera, &framing)
            }
            SceneMode::Aether => mode::frame_aether(
                camera,
                &AetherView {
                    distance: self.aether.camera_distance * zoom,
                    pointer_ndc: self.pointer_ndc,
                    parallax_strength: parallax,
                    target: pan,
                    orbit: yaw,
                    elevation: pitch,
                },
            ),
        }
    }

    pub(crate) fn settled_camera(&self, mode: SceneMode) -> Camera {
        let mut camera = self.camera;
        self.frame_with(&mut camera, mode, 0.0, 1.0);
        camera
    }

    pub fn facing_rotation(&self, mode: SceneMode) -> cgmath::Quaternion<f32> {
        let camera = self.settled_camera(mode);
        mode::billboard_rotation(camera.eye, camera.target)
    }

    pub fn fit_placement(&self, mode: SceneMode, height: f32, fill: f32) -> Vector3<f32> {
        let camera = self.settled_camera(mode);
        let distance = mode::fit_distance(camera.fovy, height, fill);
        camera.eye.to_vec() + camera.forward() * distance
    }

    pub(super) fn scene_presence(&self) -> f32 {
        let base = |m: SceneMode| if matches!(m, SceneMode::Aether) { 1.0 } else { 0.0 };
        if self.scene_transition.active {
            let a = base(self.scene_transition.from);
            let b = base(self.scene_transition.to);
            a + (b - a) * self.scene_transition.eased()
        } else {
            base(self.scene_mode)
        }
    }

    /// Poses the camera for this frame, between the two modes' while one gives way to the other.
    pub(super) fn pose_camera(&mut self) {
        if self.scene_transition.active {
            let p = self.scene_transition.eased();
            let (from, to) = (self.scene_transition.from, self.scene_transition.to);
            let mut c0 = self.camera;
            self.frame_for(&mut c0, from);
            let mut c1 = self.camera;
            self.frame_for(&mut c1, to);
            self.camera.eye = c0.eye + (c1.eye - c0.eye) * p;
            self.camera.target = c0.target + (c1.target - c0.target) * p;
            self.camera.up = Vector3::unit_y();
        } else {
            let mut c = self.camera;
            self.frame_for(&mut c, self.scene_mode);
            self.camera = c;
        }
    }
}
