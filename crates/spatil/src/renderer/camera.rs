use cgmath::{EuclideanSpace, Vector3};
use spatil_config::SceneMode;
use spatil_world::camera::Camera;

use super::WgpuState;
use crate::scene::camera_controller::CameraController;
use crate::scene::mode::{self, AetherView};

pub const IDLE_STEP_BACK: f32 = 0.04;

impl WgpuState {
    pub(super) fn frame_for(&self, camera: &mut Camera, mode: SceneMode) {
        let parallax = if self.parallax_frozen { 0.0 } else { self.aether.parallax() };
        self.frame_with(camera, mode, parallax, self.step_back(), &self.camera_controller);
    }

    /// Idle: the world steps back 4% along the view, then returns to the exact pose.
    fn step_back(&self) -> f32 {
        1.0 + IDLE_STEP_BACK * self.idle_dim.clamp(0.0, 1.0)
    }

    /// The eye `controller` poses this frame, without the pointer's parallax: another output's
    /// own view in `independent`.
    pub(crate) fn eye_of(&self, controller: &CameraController) -> Camera {
        let mut camera = self.eye;
        self.frame_with(&mut camera, self.scene_mode, 0.0, self.step_back(), controller);
        camera
    }

    fn frame_with(&self, camera: &mut Camera, mode: SceneMode, parallax: f32, step_back: f32, controller: &CameraController) {
        let (yaw, pitch, pan, zoom) = controller.smoothed();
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

    /// Strata: the live controller may not pitch the eye under the floor; nothing in Aether.
    fn hold_eye_above_floor(&mut self) {
        let floor = match self.scene_mode {
            SceneMode::Strata => {
                let framing = self.strata.camera_framing();
                let c = &self.camera_controller;
                let lowest = framing.floor.map_or(-90.0, |f| mode::min_elevation(c.pan.y, framing.distance * c.zoom, f));
                lowest - framing.elevation
            }
            SceneMode::Aether => -90.0,
        };
        self.camera_controller.hold_pitch_above(floor);
    }

    pub(crate) fn settled_camera(&self, mode: SceneMode) -> Camera {
        self.settled_camera_with(mode, &self.camera_controller)
    }

    pub(crate) fn settled_camera_with(&self, mode: SceneMode, controller: &CameraController) -> Camera {
        let mut camera = self.eye;
        self.frame_with(&mut camera, mode, 0.0, 1.0, controller);
        camera
    }

    pub fn facing_rotation(&self, mode: SceneMode) -> cgmath::Quaternion<f32> {
        let camera = self.settled_camera(mode);
        mode::billboard_rotation(camera.eye, camera.target)
    }

    /// Facing the eye from `point`, upright: a window there looks straight at you.
    pub fn facing_from(&self, mode: SceneMode, point: Vector3<f32>) -> cgmath::Quaternion<f32> {
        let camera = self.settled_camera(mode);
        mode::billboard_rotation(camera.eye, cgmath::Point3::from_vec(point))
    }

    pub fn fit_placement(&self, mode: SceneMode, height: f32, fill: f32) -> Vector3<f32> {
        self.fit_placement_through(mode, height, fill, [0.0, 0.0], &self.camera_controller)
    }

    /// The same depth, on the ray through `centre` of the image plane at distance 1 (an
    /// output's slice centre), so the window faces the eye as one on the primary does.
    pub fn fit_placement_through(&self, mode: SceneMode, height: f32, fill: f32, centre: [f32; 2], controller: &CameraController) -> Vector3<f32> {
        use cgmath::InnerSpace;
        let camera = self.settled_camera_with(mode, controller);
        let distance = mode::fit_distance(camera.fovy, height, fill);
        let forward = camera.forward();
        let right = forward.cross(camera.up).normalize();
        let up = right.cross(forward);
        camera.eye.to_vec() + (forward + right * centre[0] + up * centre[1]) * distance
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
        self.hold_eye_above_floor();
        if self.scene_transition.active {
            let p = self.scene_transition.eased();
            let (from, to) = (self.scene_transition.from, self.scene_transition.to);
            let mut c0 = self.eye;
            self.frame_for(&mut c0, from);
            let mut c1 = self.eye;
            self.frame_for(&mut c1, to);
            self.eye.eye = c0.eye + (c1.eye - c0.eye) * p;
            self.eye.target = c0.target + (c1.target - c0.target) * p;
            self.eye.up = Vector3::unit_y();
        } else {
            let mut c = self.eye;
            self.frame_for(&mut c, self.scene_mode);
            self.eye = c;
        }
    }
}
