//! The panes, the camera, and the springs that move them.

use cgmath::{Deg, InnerSpace, Matrix4, Point3, Quaternion, Rotation3, Vector3, Zero};
use spatil_config::{SpatilConfig, Strata};
use spatil_hud::motion::spring_step;
use spatil_hud::world::pipeline::Camera;

/// Pixels per world unit, as the compositor maps window sizes.
pub const WORLD_SCALE: f32 = 1000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Lit and casting a shadow.
    Works,
    /// An unlit outline.
    Planned,
}

#[derive(Debug, Clone)]
pub struct Pane {
    pub id: u32,
    pub name: String,
    pub status: Status,
    /// World units.
    pub size: [f32; 2],
    pub pos: Vector3<f32>,
    pub goal: Vector3<f32>,
    vel: Vector3<f32>,
}

pub struct Scene {
    pub panes: Vec<Pane>,
    pub strata: Strata,
    pub stiffness: f32,
    pub damping: f32,
    pub look: Vector3<f32>,
    look_goal: Vector3<f32>,
    look_vel: Vector3<f32>,
}

impl Scene {
    pub fn new(config: &SpatilConfig) -> Self {
        let strata = config.scene_graph.strata.clone();
        let (y, z) = (strata.window_base_y, strata.window_base_z);
        let pane = |id: u32, name: &str, status: Status, w: f32, h: f32, x: f32, dz: f32| {
            let pos = Vector3::new(x, y, z + dz);
            Pane { id, name: name.into(), status, size: [w / WORLD_SCALE, h / WORLD_SCALE], pos, goal: pos, vel: Vector3::zero() }
        };
        Self {
            panes: vec![
                pane(1, "The 3D scene graph", Status::Works, 860.0, 540.0, -0.95, 0.0),
                pane(2, "Throw and glide", Status::Works, 860.0, 540.0, 0.0, 0.1),
                pane(3, "Strata", Status::Works, 860.0, 540.0, 0.95, 0.0),
                pane(4, "Curved walls", Status::Planned, 820.0, 520.0, -2.3, -1.7),
                pane(5, "Session restore", Status::Planned, 820.0, 520.0, 0.6, -2.6),
            ],
            stiffness: config.animation.spring_stiffness,
            damping: config.animation.spring_damping,
            strata,
            look: Vector3::zero(),
            look_goal: Vector3::zero(),
            look_vel: Vector3::zero(),
        }
    }

    pub fn pane_mut(&mut self, id: u32) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    pub fn look_at(&mut self, point: Vector3<f32>) {
        self.look_goal = point;
    }

    pub fn reset_view(&mut self) {
        self.look_goal = Vector3::zero();
    }

    /// Advances every spring; false once nothing moves, so the page can stop drawing.
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        let dt = (dt_ms / 1000.0).min(0.05);
        let (k, c) = (self.stiffness, self.damping);
        let mut moving = false;
        let mut step = |pos: &mut Vector3<f32>, vel: &mut Vector3<f32>, goal: Vector3<f32>| {
            for i in 0..3 {
                (pos[i], vel[i]) = spring_step(pos[i], vel[i], goal[i], k, c, dt);
            }
            let settled = (goal - *pos).magnitude2() < 1e-8 && vel.magnitude2() < 1e-8;
            if settled {
                *pos = goal;
                *vel = Vector3::zero();
            }
            moving |= !settled;
        };
        for pane in &mut self.panes {
            step(&mut pane.pos, &mut pane.vel, pane.goal);
        }
        step(&mut self.look, &mut self.look_vel, self.look_goal);
        moving
    }

    /// Strata's framing around the current look point.
    pub fn camera(&self, aspect: f32) -> Camera {
        let mut camera = Camera::new(aspect);
        let (elev, orbit, d) = (self.strata.camera_elevation.to_radians(), self.strata.camera_orbit.to_radians(), self.strata.camera_distance);
        let target = Point3::new(self.look.x, self.look.y, self.look.z);
        camera.target = target;
        camera.eye = target + Vector3::new(d * orbit.sin() * elev.cos(), d * elev.sin(), d * orbit.cos() * elev.cos());
        camera
    }

    /// A pane on the unit quad, reclined by `window_pitch`.
    pub fn model(&self, pane: &Pane) -> Matrix4<f32> {
        let tilt = Quaternion::from_angle_x(Deg(-self.strata.window_pitch));
        Matrix4::from_translation(pane.pos) * Matrix4::from(tilt) * Matrix4::from_nonuniform_scale(pane.size[0], pane.size[1], 1.0)
    }

    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({
            "windows": self.panes.iter().map(|p| serde_json::json!({
                "id": p.id,
                "title": p.name,
                "status": match p.status { Status::Works => "works", Status::Planned => "planned" },
                "position": [p.goal.x, p.goal.y, p.goal.z],
            })).collect::<Vec<_>>(),
            "look_at": [self.look_goal.x, self.look_goal.y, self.look_goal.z],
        })
    }
}
