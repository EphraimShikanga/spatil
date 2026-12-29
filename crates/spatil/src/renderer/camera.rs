use cgmath::Vector3;
use spatil_config::SceneMode;
use spatil_world::body::{Body, Family, Pose};
use spatil_world::camera::Camera;
use spatil_world::mode::fit_distance;

use super::WgpuState;
use super::state::family_of;

pub const IDLE_STEP_BACK: f32 = 0.04;

impl WgpuState {
    pub(crate) fn family(&self) -> Family {
        self.family_in(self.scene_mode)
    }

    pub(crate) fn family_in(&self, mode: SceneMode) -> Family {
        family_of(mode, self.strata.grid_level, self.primary_height)
    }

    /// Where a window's pixels are the primary's own: one screen's height in front of you.
    pub(crate) fn working_distance(&self) -> f32 {
        self.reading_distance(self.primary_height)
    }

    /// The same for a main monitor `height` units tall.
    pub(crate) fn reading_distance(&self, height: f32) -> f32 {
        fit_distance(self.eye.fovy, height, 1.0)
    }

    /// The eye `body` sees through this frame. Idle, the world steps back 4% along the view,
    /// then returns to the exact pose.
    pub(crate) fn eye_of(&self, body: &Body) -> Camera {
        let mut camera = self.eye;
        body.pose().aim(&mut camera, self.working_distance());
        let back = self.working_distance() * IDLE_STEP_BACK * self.idle_dim.clamp(0.0, 1.0);
        camera.eye -= body.pose().forward() * back;
        camera
    }

    /// Where something `height` tall fills `fill` of the primary's height, on the ray through
    /// `centre` of the image plane at distance 1 (an output's slice centre).
    pub fn fit_placement(&self, height: f32, fill: f32, centre: [f32; 2], pose: &Pose) -> Vector3<f32> {
        pose.position + pose.through(centre) * fit_distance(self.eye.fovy, height, fill)
    }

    /// Whether nothing shows through a window that its app draws solid.
    pub(crate) fn windows_are_solid(&self) -> bool {
        self.scene_presence() == 0.0 || self.aether.glass_alpha >= 1.0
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

    pub(super) fn pose_camera(&mut self) {
        self.eye = self.eye_of(&self.body);
    }
}
