//! The landing's world: panes, the camera and its lens shift, and the springs and physics that move them.

use cgmath::{Deg, InnerSpace, Matrix4, Point3, SquareMatrix, Vector3, Vector4, Zero};
use serde::Deserialize;
use spatil_config::{SceneMode, SpatilConfig};
use spatil_hud::motion::{EASE_IN_OUT, Tween};
use spatil_hud::world::sky;
use spatil_hud::world::tidewater::TidewaterFrame;
use spatil_world::arrange;
use spatil_world::camera::OPENGL_TO_WGPU_MATRIX;
use spatil_world::memory::Place;
use spatil_world::sound::{self, Voice};
use spatil_world::spring::spring_step;

/// Site units per compositor unit: the site's panes are about a third of a window's size, so a
/// length read from a config is scaled by this.
mod history;
pub use history::{Event, REPLAY_MS};
use history::Memory;

pub const SITE_SCALE: f32 = 0.36;
/// The site shows Strata reclined, whatever the compositor's default lean.
pub const SITE_REVEAL_PITCH: f32 = 45.0;
/// Floats per pane in [`Scene::export`]: a CSS `matrix3d`, opacity, view depth, visible.
pub const STRIDE: usize = 20;
/// A CSS pixel of a pane, in units.
const UNIT_PER_PX: f32 = 0.001;
const HELD_LIFT: f32 = 0.034;
const FRAMED_LIFT: f32 = 0.05;
const AETHER_LIFT: f32 = 0.12;
const PRESENT_DIM: f32 = 0.45;
const MINIMIZED_FADE: f32 = 0.45;
/// World units per second under which a throw stops gliding.
const GLIDE_STOP: f32 = 0.03;
/// A pane let go this close to the floor stands on it.
const FLOOR_SNAP: f32 = 0.03;
/// A release moving down faster than this, and mostly down, is a flick that minimizes.
const RELEASE_STILL_MS: f64 = 150.0;
const FLICK_SPEED: f32 = 1.1;
const SETTLE: f32 = 1e-4;
/** Panes this far from the eye have faded out. */
const FAR: f32 = 7.0;
/// The Tidewater design's units per page unit: its swell and fog, against these panes.
const WORLD_UNIT: f32 = 12.0;
const WORLD_FADE_MS: f32 = 900.0;
/// Tidewater's water stands this far above the floor, so it lies under its windows.
const WATER_LEVEL: f32 = 0.06;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Works,
    Designed,
    Planned,
    Idea,
}

impl Status {
    fn opacity(self) -> f32 {
        match self {
            Status::Works => 1.0,
            Status::Designed => 0.85,
            Status::Planned => 0.78,
            Status::Idea => 0.52,
        }
    }
}

/// How a pane takes part in chapter 0's reveal: where it goes as the reveal plays, and when it fades in.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct RevealSpec {
    #[serde(default)]
    pub offset: [f32; 3],
    /// Leans back to `SITE_REVEAL_PITCH`, Strata's reclined look.
    #[serde(default)]
    pub recline: bool,
    #[serde(default)]
    pub yaw: f32,
    /// The reveal's progress over which the pane fades in; `[0, 0]` is always shown.
    #[serde(default)]
    pub fade: [f32; 2],
    /// Comes down to stand on the floor as the reveal plays.
    #[serde(default)]
    pub land: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PaneSpec {
    #[serde(default)]
    pub title: String,
    /// World units.
    pub w: f32,
    pub h: f32,
    /// Where the pivot stands.
    pub pos: [f32; 3],
    /// Degrees the top leans away from the camera.
    #[serde(default)]
    pub pitch: f32,
    #[serde(default)]
    pub yaw: f32,
    /// The point of the pane that `pos` places, in -0.5..=0.5 across and up; the bottom edge's middle by default.
    #[serde(default = "bottom_middle")]
    pub pivot: [f32; 2],
    #[serde(default)]
    pub status: Status,
    /// Whether it drops a shadow on the floor; Works panes do unless told otherwise.
    #[serde(default)]
    pub shadow: Option<bool>,
    #[serde(default)]
    pub reveal: Option<RevealSpec>,
    #[serde(default)]
    pub hidden: bool,
    /// The chapter it stands in; the console numbers the windows of one chapter.
    #[serde(default)]
    pub chapter: u32,
}

fn bottom_middle() -> [f32; 2] {
    [0.0, -0.5]
}

#[derive(Debug, Clone, Copy, Default)]
struct Spring {
    value: f32,
    vel: f32,
    goal: f32,
}

impl Spring {
    fn new(v: f32) -> Self {
        Self { value: v, vel: 0.0, goal: v }
    }

    fn snap(&mut self) {
        self.value = self.goal;
        self.vel = 0.0;
    }

    fn tick(&mut self, k: f32, c: f32, dt: f32) -> bool {
        (self.value, self.vel) = spring_step(self.value, self.vel, self.goal, k, c, dt);
        let settled = (self.goal - self.value).abs() < SETTLE && self.vel.abs() < SETTLE * 10.0;
        if settled {
            self.snap();
        }
        !settled
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Spring3([Spring; 3]);

impl Spring3 {
    fn new(v: Vector3<f32>) -> Self {
        Self([Spring::new(v.x), Spring::new(v.y), Spring::new(v.z)])
    }
    fn value(&self) -> Vector3<f32> {
        Vector3::new(self.0[0].value, self.0[1].value, self.0[2].value)
    }
    fn goal(&self) -> Vector3<f32> {
        Vector3::new(self.0[0].goal, self.0[1].goal, self.0[2].goal)
    }
    fn set_goal(&mut self, g: Vector3<f32>) {
        for i in 0..3 {
            self.0[i].goal = g[i];
        }
    }
    /// Moves it there now, with no velocity.
    fn place(&mut self, v: Vector3<f32>) {
        for i in 0..3 {
            self.0[i] = Spring::new(v[i]);
        }
    }
    fn snap(&mut self) {
        self.0.iter_mut().for_each(Spring::snap);
    }
    fn tick(&mut self, k: f32, c: f32, dt: f32) -> bool {
        let mut moving = false;
        for s in &mut self.0 {
            moving |= s.tick(k, c, dt);
        }
        moving
    }
}

/// A camera pose: the eye, where it looks, and the lens.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Pose {
    pub eye: [f32; 3],
    /// Degrees below the horizon.
    #[serde(default)]
    pub pitch: f32,
    /// Degrees to the left of −z.
    #[serde(default)]
    pub yaw: f32,
    /// Where the horizon sits, in NDC: 0 is the middle of the screen, 1 the top.
    #[serde(default)]
    pub shift: f32,
    /// Vertical field of view, degrees.
    pub fovy: f32,
}

impl Pose {
    fn to_array(self) -> [f32; 7] {
        [self.eye[0], self.eye[1], self.eye[2], self.pitch, self.yaw, self.shift, self.fovy]
    }
    fn from_array(a: [f32; 7]) -> Self {
        Self { eye: [a[0], a[1], a[2]], pitch: a[3], yaw: a[4], shift: a[5], fovy: a[6] }
    }

    pub fn forward(&self) -> Vector3<f32> {
        let (p, y) = (self.pitch.to_radians(), self.yaw.to_radians());
        Vector3::new(-y.sin() * p.cos(), -p.sin(), -y.cos() * p.cos())
    }

    pub fn view_proj(&self, aspect: f32) -> Matrix4<f32> {
        let eye = Point3::new(self.eye[0], self.eye[1], self.eye[2]);
        let view = Matrix4::look_at_rh(eye, eye + self.forward(), Vector3::unit_y());
        let proj = cgmath::perspective(Deg(self.fovy.clamp(5.0, 120.0)), aspect, 0.05, 200.0);
        // A lens shift: every point moves up the screen by `shift`, so verticals stay vertical.
        let mut shift = Matrix4::identity();
        shift.w.y = self.shift;
        shift * OPENGL_TO_WGPU_MATRIX * proj * view
    }
}

/// The settings a config can change, already in site units.
#[derive(Debug, Clone)]
pub struct Look {
    pub stiffness: f32,
    pub damping: f32,
    pub glide_damping: f32,
    pub tether_stiffness: f32,
    pub minimize_depth: f32,
    pub present_fill: f32,
    pub present_ms: f32,
    pub switch_ms: f32,
    pub reveal_pitch: f32,
    pub strata: spatil_config::Strata,
    pub aether: spatil_config::Aether,
}

impl Look {
    pub fn from_config(c: &SpatilConfig) -> Self {
        let mut strata = c.scene_graph.strata.clone();
        strata.grid_spacing *= SITE_SCALE;
        strata.fog_density /= SITE_SCALE;
        let mut aether = c.scene_graph.aether.clone();
        aether.particle_size *= SITE_SCALE;
        aether.fog_density /= SITE_SCALE;
        aether.field_width *= SITE_SCALE;
        aether.field_height *= SITE_SCALE;
        aether.field_depth *= SITE_SCALE;
        Self {
            stiffness: c.animation.spring_stiffness,
            damping: c.animation.spring_damping,
            glide_damping: c.animation.damping,
            tether_stiffness: c.animation.tether_stiffness,
            minimize_depth: c.scene_graph.minimize_depth * SITE_SCALE,
            // The page's frames present a pane at 600 px of 1440, its design's size.
            present_fill: c.input.present_fill.clamp(0.1, 1.0) * 0.52,
            present_ms: c.animation.present_ms,
            switch_ms: c.animation.switch_ms,
            reveal_pitch: SITE_REVEAL_PITCH,
            strata,
            aether,
        }
    }
}

struct Held {
    offset: Vector3<f32>,
    plane_point: Vector3<f32>,
    normal: Vector3<f32>,
    samples: Vec<(f64, Vector3<f32>)>,
}

pub struct Pane {
    pub title: String,
    pub chapter: u32,
    pub size: [f32; 2],
    pivot: [f32; 2],
    pub status: Status,
    casts: bool,
    /// Where it rests, and the angles it rests at.
    home: Vector3<f32>,
    pitch: f32,
    yaw: f32,
    pos: Spring3,
    lift: Spring,
    fade: Spring,
    held: Option<Held>,
    glide: Option<Vector3<f32>>,
    pub minimized: bool,
    pub hidden: bool,
    reveal: Option<RevealSpec>,
    tether: Option<(usize, Vector3<f32>)>,
    /// Degrees turned from its resting yaw, on a spring.
    turn: Spring,
    /// Moving on the slow spring of a drift, until it arrives.
    soft: bool,
    /// The element's CSS size, px.
    element: [f32; 2],
    /// A hash in 0..1, so Aether lifts panes to different heights.
    jitter: f32,
    /// 1, or 0 while it stands in the way of a framed pane.
    clear: Spring,
    /// The visitor has thrown it, so it is kept within `Scene::reach`.
    thrown: bool,
}

impl Pane {
    fn new(spec: &PaneSpec, index: usize) -> Self {
        let home = Vector3::from(spec.pos);
        Self {
            title: spec.title.clone(),
            chapter: spec.chapter,
            size: [spec.w, spec.h],
            pivot: spec.pivot,
            status: spec.status,
            casts: spec.shadow.unwrap_or(spec.status == Status::Works),
            home,
            pitch: spec.pitch,
            yaw: spec.yaw,
            pos: Spring3::new(home),
            lift: Spring::new(0.0),
            fade: Spring::new(1.0),
            held: None,
            glide: None,
            minimized: false,
            hidden: spec.hidden,
            reveal: spec.reveal,
            tether: None,
            turn: Spring::new(0.0),
            soft: false,
            element: [spec.w * 1000.0, spec.h * 1000.0],
            jitter: ((index as f32 * 12.9898).sin() * 43758.547).fract().abs(),
            clear: Spring::new(1.0),
            thrown: false,
        }
    }

    fn normal(&self) -> Vector3<f32> {
        let (p, y) = (self.pitch.to_radians(), (self.yaw + self.turn.value).to_radians());
        Vector3::new(y.sin() * p.cos(), p.sin(), y.cos() * p.cos())
    }
}

/// Where a pane is drawn this frame, after the reveal, Aether, a lift and presenting.
#[derive(Debug, Clone, Copy)]
struct Placed {
    pos: Vector3<f32>,
    pitch: f32,
    yaw: f32,
    opacity: f32,
}

/// Each bent pane's flat home and yaw, and the eye (x, z) they bend around.
#[derive(Debug, Clone)]
struct BendBase {
    flat: Vec<(usize, Vector3<f32>, f32)>,
    eye: [f32; 2],
}

pub struct Scene {
    pub panes: Vec<Pane>,
    pub look: Look,
    camera: [Spring; 7],
    /// The pose the page last asked for, which `reset_view` returns to.
    rest: Pose,
    reveal: Spring,
    aether: Tween,
    aether_on: bool,
    present: Tween,
    dim: Tween,
    presented: Option<usize>,
    /// The pane presented before this one, on its way back.
    leaving: Option<(usize, Tween)>,
    /// Where a thrown pane may come to rest: left, right and top, CSS px.
    pub reach: Option<[f32; 3]>,
    pub origin: Vector3<f32>,
    /// The chapter the console speaks to.
    pub group: u32,
    /// CSS px.
    pub viewport: [f32; 2],
    /// Where a presented pane centres, as fractions of the viewport.
    pub present_at: [f32; 2],
    /// Reduced motion: every spring and tween arrives at once.
    pub cut: bool,
    pub shadows: bool,
    pub grid: bool,
    pub particles: bool,
    /// While walls are bent: what they bend from.
    bend_base: Option<BendBase>,
    pub memory: Memory,
    /// Whether Tidewater shows, and how far it has faded in over the grid.
    pub tidewater: bool,
    world_mix: Tween,
    /// The water's clock, s.
    water_time: f32,
    /// The visitor's hour, which the sky follows unless `hour` sets another.
    pub clock_hour: f32,
    pub hour: Option<f32>,
    sky_hour: Option<f32>,
    /// Still water: the world is drawn only when something else changes.
    pub calm: bool,
    /// How far the fog reaches, against the landing page's.
    pub fog_reach: f32,
    /// How high Aether lifts panes, against the landing page's.
    pub aether_lift: f32,
}

impl Scene {
    pub fn new(config: &SpatilConfig, specs: &[PaneSpec], pose: Pose) -> Self {
        let look = Look::from_config(config);
        let aether = if config.scene_graph.scene_mode() == SceneMode::Aether { 1.0 } else { 0.0 };
        let panes: Vec<Pane> = specs.iter().enumerate().map(|(i, s)| Pane::new(s, i)).collect();
        let start = panes.iter().map(|p| Place { home: p.home.into(), yaw: p.yaw, minimized: false }).collect();
        Self {
            panes,
            memory: Memory::new(start),
            tidewater: false,
            world_mix: Tween::new(0.0, WORLD_FADE_MS, EASE_IN_OUT),
            water_time: 0.0,
            clock_hour: 12.0,
            hour: None,
            sky_hour: None,
            calm: false,
            fog_reach: 1.0,
            aether_lift: 1.0,
            camera: pose.to_array().map(Spring::new),
            rest: pose,
            reveal: Spring::new(0.0),
            aether: Tween::new(aether, look.switch_ms, EASE_IN_OUT),
            aether_on: aether > 0.5,
            present: Tween::new(0.0, look.present_ms, EASE_IN_OUT),
            dim: Tween::new(0.0, look.present_ms, EASE_IN_OUT),
            presented: None,
            leaving: None,
            reach: None,
            origin: Vector3::zero(),
            group: 0,
            viewport: [1440.0, 900.0],
            present_at: [0.5, 0.5],
            cut: false,
            shadows: true,
            grid: true,
            particles: true,
            bend_base: None,
            look,
        }
    }

    pub fn apply_config(&mut self, config: &SpatilConfig) {
        self.look = Look::from_config(config);
        self.set_aether(config.scene_graph.scene_mode() == SceneMode::Aether);
    }

    pub fn aspect(&self) -> f32 {
        self.viewport[0] / self.viewport[1].max(1.0)
    }

    pub fn pose(&self) -> Pose {
        Pose::from_array(self.camera.map(|s| s.value))
    }

    pub fn view_proj(&self) -> Matrix4<f32> {
        self.pose().view_proj(self.aspect())
    }

    pub fn camera_goal(&mut self, pose: Pose) {
        if pose != self.rest {
            self.log(Event::Camera(pose));
        }
        self.rest = pose;
        self.aim(pose);
    }

    fn aim(&mut self, pose: Pose) {
        for (s, g) in self.camera.iter_mut().zip(pose.to_array()) {
            s.goal = g;
            if self.cut {
                s.snap();
            }
        }
    }

    /// Jumps the camera to `pose` with no travel.
    pub fn camera_cut(&mut self, pose: Pose) {
        self.camera_goal(pose);
        self.camera.iter_mut().for_each(Spring::snap);
    }

    pub fn look_at(&mut self, point: Vector3<f32>) {
        let mut pose = self.pose();
        let back = pose.forward() * 1.5;
        let eye = self.origin + point - back;
        pose.eye = eye.into();
        self.aim(pose);
    }

    pub fn reset_view(&mut self) {
        self.aim(self.rest);
    }

    pub fn set_reveal(&mut self, goal: f32) {
        self.reveal.goal = goal.clamp(0.0, 1.0);
        if self.cut {
            self.reveal.snap();
        }
    }

    pub fn reveal(&self) -> f32 {
        self.reveal.value.clamp(0.0, 1.0)
    }

    pub fn set_aether(&mut self, on: bool) {
        let ms = if self.cut { 0.0 } else { self.look.switch_ms };
        let mut tween = Tween::new(self.aether.value(), ms, EASE_IN_OUT);
        tween.set(if on { 1.0 } else { 0.0 });
        self.aether = tween;
        self.aether_on = on;
    }

    pub fn aether(&self) -> f32 {
        self.aether.value()
    }

    pub fn is_aether(&self) -> bool {
        self.aether_on
    }

    pub fn dim(&self) -> f32 {
        self.dim.value()
    }

    pub fn presented(&self) -> Option<usize> {
        self.presented
    }

    pub fn set_element_size(&mut self, i: usize, w: f32, h: f32) {
        if let Some(p) = self.panes.get_mut(i) {
            p.element = [w.max(1.0), h.max(1.0)];
        }
    }

    /// Places a pane in the plane `z` so that, from the camera as it is now, it covers the
    /// screen rectangle `rect` (CSS px): how the poster hands over to the world.
    pub fn place_on_screen(&mut self, i: usize, rect: [f32; 4], z: f32) {
        let Some(a) = self.hit_plane(rect[0], rect[1], Vector3::new(0.0, 0.0, z), Vector3::unit_z()) else { return };
        let Some(b) = self.hit_plane(rect[0] + rect[2], rect[1] + rect[3], Vector3::new(0.0, 0.0, z), Vector3::unit_z()) else { return };
        let Some(p) = self.panes.get_mut(i) else { return };
        let (w, h) = ((b.x - a.x).abs(), (a.y - b.y).abs());
        let centre = (a + b) / 2.0;
        p.size = [w, h];
        p.element = [rect[2].max(1.0), rect[3].max(1.0)];
        p.pitch = 0.0;
        p.yaw = 0.0;
        p.home = centre + Vector3::new(p.pivot[0] * w, p.pivot[1] * h, 0.0);
        p.pos.place(p.home);
        let place = Place { home: p.home.into(), yaw: p.yaw + p.turn.goal, minimized: p.minimized };
        self.memory.set_start(i, place);
    }

    /// Puts pane `i` at `home`, turned by `yaw` degrees and `size` units large, as where it was laid out.
    pub fn seat(&mut self, i: usize, home: Vector3<f32>, yaw: f32, size: [f32; 2]) {
        let Some(p) = self.panes.get_mut(i) else { return };
        p.size = size;
        p.element = size.map(|v| (v / UNIT_PER_PX).max(1.0));
        p.yaw = yaw;
        p.home = home;
        p.pos.place(home);
        self.memory.set_start(i, Place { home: home.into(), yaw, minimized: false });
    }

    fn ray(&self, sx: f32, sy: f32) -> Option<(Vector3<f32>, Vector3<f32>)> {
        let inv = self.view_proj().invert()?;
        let ndc = [2.0 * sx / self.viewport[0] - 1.0, 1.0 - 2.0 * sy / self.viewport[1]];
        let unproject = |z: f32| {
            let v = inv * Vector4::new(ndc[0], ndc[1], z, 1.0);
            v.truncate() / v.w
        };
        let (near, far) = (unproject(0.0), unproject(1.0));
        Some((near, (far - near).normalize()))
    }

    fn hit_plane(&self, sx: f32, sy: f32, point: Vector3<f32>, normal: Vector3<f32>) -> Option<Vector3<f32>> {
        let (origin, dir) = self.ray(sx, sy)?;
        let denom = dir.dot(normal);
        if denom.abs() < 1e-5 {
            return None;
        }
        let t = (point - origin).dot(normal) / denom;
        (t > 0.0).then(|| origin + dir * t)
    }

    pub fn grab(&mut self, i: usize, sx: f32, sy: f32, now_ms: f64) {
        let Some(p) = self.panes.get(i) else { return };
        let (point, normal) = (p.pos.value(), p.normal());
        let Some(hit) = self.hit_plane(sx, sy, point, normal) else { return };
        let p = &mut self.panes[i];
        p.held = Some(Held { offset: point - hit, plane_point: point, normal, samples: vec![(now_ms, point)] });
        p.glide = None;
        p.soft = false;
        p.lift.goal = HELD_LIFT;
        self.memory.now = now_ms;
        self.log(Event::Grab(i));
    }

    pub fn drag(&mut self, sx: f32, sy: f32, now_ms: f64) {
        let Some(i) = self.panes.iter().position(|p| p.held.is_some()) else { return };
        let held = self.panes[i].held.as_ref().unwrap();
        let Some(hit) = self.hit_plane(sx, sy, held.plane_point, held.normal) else { return };
        let raw = hit + held.offset;
        let p = &mut self.panes[i];
        p.pos.place(Vector3::new(raw.x, raw.y.max(0.0), raw.z));
        let held = p.held.as_mut().unwrap();
        // Unclamped, so a flick down still reads as one when the floor stops the pane.
        held.samples.push((now_ms, raw));
        if held.samples.len() > 8 {
            held.samples.remove(0);
        }
        let at = p.pos.value();
        self.memory.now = now_ms;
        self.log(Event::Hold(i, at.into()));
    }

    /// Lets go of the held pane: it glides, or a flick down minimizes it. True if it minimized.
    pub fn release(&mut self, now_ms: f64) -> bool {
        let Some(i) = self.panes.iter().position(|p| p.held.is_some()) else { return false };
        let p = &mut self.panes[i];
        let held = p.held.take().unwrap();
        let velocity = release_velocity(&held.samples, now_ms);
        let moved = held.samples.len() >= 2;
        let minimized = velocity.y < -FLICK_SPEED && -velocity.y > velocity.x.abs() * 1.5;
        self.memory.now = now_ms;
        self.log(Event::Release { pane: i, velocity: velocity.into(), moved, minimized });
        if minimized {
            self.minimize(i);
            return true;
        }
        if moved && let Some(before) = self.place(i) {
            self.remember(i, before);
        }
        let p = &mut self.panes[i];
        p.lift.goal = 0.0;
        if !moved {
            return false;
        }
        p.thrown = true;
        if velocity.magnitude() < GLIDE_STOP {
            let at = p.pos.value();
            let home = self.rest_at(i, at);
            let p = &mut self.panes[i];
            p.home = home;
            p.pos.set_goal(home);
        } else {
            p.glide = Some(velocity);
        }
        false
    }

    /// Where pane `i` comes to rest when let go at `at`: there, unless out of reach or just off the floor.
    fn rest_at(&self, i: usize, at: Vector3<f32>) -> Vector3<f32> {
        let mut home = self.within_reach(i, at);
        if home.y < FLOOR_SNAP {
            home.y = 0.0;
        }
        home
    }

    /// `home` for pane `i`, moved so that from the chapter's camera all of it stands within
    /// `reach`, or its middle does if it is too wide.
    fn within_reach(&self, i: usize, home: Vector3<f32>) -> Vector3<f32> {
        let Some([left, right, top]) = self.reach else { return home };
        let p = &self.panes[i];
        let away = self.rest.eye[2] - home.z;
        if p.tether.is_some() || away < 0.1 {
            return home;
        }
        let lens = (self.rest.fovy.to_radians() / 2.0).tan();
        let half = lens * self.aspect() * away;
        let at = |px: f32| self.rest.eye[0] + (2.0 * px / self.viewport[0] - 1.0) * half;
        let (lo, hi) = (at(left) + p.size[0] / 2.0, at(right) - p.size[0] / 2.0);
        let x = if lo < hi { home.x.clamp(lo, hi) } else { (lo + hi) / 2.0 };
        let up = (1.0 - 2.0 * top / self.viewport[1] - self.rest.shift) * lens;
        let (sin, cos) = self.rest.pitch.to_radians().sin_cos();
        let ceiling = self.rest.eye[1] + away * (up * cos - sin) / (cos + up * sin);
        let highest = (ceiling - (0.5 - p.pivot[1]) * p.size[1]).max(0.0);
        Vector3::new(x, home.y.min(highest), home.z)
    }

    /// Brings back the chapter's thrown panes that stand out of reach, as after a resize or in a
    /// restored arrangement; true if any had to move.
    pub fn gather(&mut self) -> bool {
        let mut moved = false;
        for i in 0..self.panes.len() {
            let p = &self.panes[i];
            if p.chapter != self.group || !p.thrown || p.held.is_some() || p.glide.is_some() {
                continue;
            }
            let home = self.within_reach(i, p.home);
            if (home - p.home).magnitude() > 1e-3 {
                let p = &mut self.panes[i];
                p.home = home;
                p.pos.set_goal(home);
                moved = true;
            }
        }
        moved
    }

    pub fn minimize(&mut self, i: usize) {
        let depth = self.look.minimize_depth;
        if let Some(before) = self.place(i).filter(|p| !p.minimized) {
            self.remember(i, before);
        }
        let Some(p) = self.panes.get_mut(i) else { return };
        p.minimized = true;
        p.glide = None;
        p.home = Vector3::new(p.pos.value().x, p.home.y, p.home.z - depth);
        p.pos.set_goal(p.home);
        p.lift.goal = 0.0;
        p.fade.goal = MINIMIZED_FADE;
    }

    pub fn restore(&mut self, i: usize) {
        let depth = self.look.minimize_depth;
        if let Some(before) = self.place(i).filter(|p| p.minimized) {
            self.remember(i, before);
            self.log(Event::Restore(i));
        }
        let Some(p) = self.panes.get_mut(i) else { return };
        if p.minimized {
            p.minimized = false;
            p.home.z += depth;
            p.pos.set_goal(p.home);
            p.fade.goal = 1.0;
        }
    }

    pub fn present(&mut self, i: usize) {
        if i >= self.panes.len() {
            return;
        }
        self.log(Event::Present(i));
        if self.presented != Some(i) {
            if let Some(before) = self.presented {
                let mut back = Tween::new(self.present.value(), self.ms(self.look.present_ms), EASE_IN_OUT);
                back.set(0.0);
                self.leaving = Some((before, back));
            }
            self.presented = Some(i);
            self.present = Tween::new(0.0, self.ms(self.look.present_ms), EASE_IN_OUT);
        }
        self.present.set(1.0);
        self.dim = Tween::new(self.dim.value(), self.ms(self.look.present_ms), EASE_IN_OUT);
        self.dim.set(PRESENT_DIM);
    }

    pub fn dismiss(&mut self) {
        if self.presented.is_some() {
            self.log(Event::Dismiss);
        }
        self.present.set(0.0);
        self.dim.set(0.0);
    }

    fn ms(&self, ms: f32) -> f32 {
        if self.cut { 0.0 } else { ms }
    }

    /// Makes `child` follow `parent` on the tether spring, keeping their offset as it is now.
    pub fn tether(&mut self, child: usize, parent: usize) {
        if child >= self.panes.len() || parent >= self.panes.len() || child == parent {
            return;
        }
        let offset = self.panes[child].pos.goal() - self.panes[parent].pos.goal();
        self.panes[child].tether = Some((parent, offset));
    }

    /// Lets a tethered pane go; it rests where the tether had brought it.
    pub fn untether(&mut self, i: usize) {
        let Some(p) = self.panes.get_mut(i) else { return };
        if p.tether.take().is_some() {
            p.home = p.pos.goal();
            p.pos.set_goal(p.home);
        }
    }

    /// Sends pane `i` to a new home and yaw (degrees), both on their springs.
    pub fn pose_pane(&mut self, i: usize, home: Vector3<f32>, yaw: f32) {
        let Some(p) = self.panes.get_mut(i) else { return };
        // Nothing sinks through the floor, but a label that stands under it stays there.
        let y = if p.home.y < 0.0 { home.y } else { home.y.max(0.0) };
        p.home = Vector3::new(home.x, y, home.z);
        p.glide = None;
        p.pos.set_goal(p.home);
        p.turn.goal = yaw - p.yaw;
    }

    /// Moves pane `i`'s home back by `dz` (forward if negative), on the slow drift spring if `soft`.
    pub fn drift(&mut self, i: usize, dz: f32, soft: bool) {
        let Some(p) = self.panes.get_mut(i) else { return };
        if p.held.is_some() {
            return;
        }
        p.home.z -= dz;
        p.glide = None;
        p.soft = soft;
        p.pos.set_goal(p.home);
    }

    /// Curved walls: bends `panes` by `amount` around the eye as it stands when the bend begins.
    pub fn bend(&mut self, panes: &[usize], amount: f32) {
        if self.bend_base.is_none() {
            let flat = panes.iter().filter_map(|&i| self.home_of(i).map(|(h, yaw)| (i, h, yaw))).collect();
            let eye = self.pose().eye;
            self.bend_base = Some(BendBase { flat, eye: [eye[0], eye[2]] });
        }
        let Some(base) = self.bend_base.clone() else { return };
        for (i, home, yaw) in base.flat {
            let (to, turn) = arrange::bend(home, yaw, base.eye, amount);
            self.pose_pane(i, to, turn);
        }
        if amount <= 0.0 {
            self.bend_base = None;
        }
    }

    /// The tidy desk: sends pane `i` back slowly, or brings it home.
    pub fn tidy(&mut self, i: usize, back: bool) {
        let depth = arrange::TIDY_DEPTH * SITE_SCALE;
        self.drift(i, if back { depth } else { -depth }, back);
    }

    /// Where pane `i` rests, and its yaw in degrees.
    pub fn home_of(&self, i: usize) -> Option<(Vector3<f32>, f32)> {
        self.panes.get(i).map(|p| (p.home, p.yaw + p.turn.goal))
    }

    /// Flies the camera to face pane `i`, lifted from its row, as Alt+Tab frames a window.
    pub fn frame(&mut self, i: usize) {
        if i < self.panes.len() {
            self.log(Event::Frame(i));
        }
        let Some(p) = self.panes.get(i) else { return };
        let mut pose = self.rest;
        let half = (pose.fovy.to_radians() / 2.0).tan();
        let d = (p.size[1] / (0.42 * 2.0 * half)).max(p.size[0] / (0.42 * 2.0 * half * self.aspect()));
        let centre = p.home + Vector3::new(-p.pivot[0] * p.size[0], FRAMED_LIFT - p.pivot[1] * p.size[1], 0.0);
        pose.pitch = 0.0;
        pose.yaw = 0.0;
        pose.shift = 0.0;
        // It centres where a presented pane does, beside the page's card.
        let aside = (2.0 * self.present_at[0] - 1.0) * half * self.aspect() * d;
        pose.eye = [centre.x - aside, centre.y, centre.z + d];
        self.aim(pose);
        let z = self.panes[i].home.z;
        for (k, q) in self.panes.iter_mut().enumerate() {
            q.lift.goal = if k == i { FRAMED_LIFT } else { 0.0 };
            q.clear.goal = if k != i && q.home.z > z + 0.01 { 0.0 } else { 1.0 };
        }
    }

    /// Fades a pane out of the way, or back, on the same spring framing clears rows with.
    pub fn set_cleared(&mut self, i: usize, cleared: bool) {
        let cut = self.cut;
        if let Some(p) = self.panes.get_mut(i) {
            p.clear.goal = if cleared { 0.0 } else { 1.0 };
            if cut {
                p.clear.snap();
            }
        }
    }

    pub fn unframe(&mut self) {
        self.log(Event::Unframe);
        for q in &mut self.panes {
            q.clear.goal = 1.0;
            if q.held.is_none() {
                q.lift.goal = 0.0;
            }
        }
        self.reset_view();
    }

    /// Advances every spring, tween and glide; false once nothing moves.
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        let dt_ms = if self.cut { 1000.0 } else { dt_ms.clamp(0.0, 50.0) };
        let dt = dt_ms / 1000.0;
        let (k, c) = (self.look.stiffness, self.look.damping);
        let mut moving = false;
        for s in &mut self.camera {
            if self.cut { s.snap() } else { moving |= s.tick(k, c, dt) }
        }
        if self.cut { self.reveal.snap() } else { moving |= self.reveal.tick(k, c, dt) }
        if self.world_mix.value() > 0.0 && !self.cut && !self.calm {
            self.water_time += dt;
            moving = true;
        }
        moving |= self.turn_sky(dt);
        if let Some((_, back)) = &mut self.leaving {
            back.tick(dt_ms);
            moving = true;
            if back.progress() >= 1.0 {
                self.leaving = None;
            }
        }
        for t in [&mut self.aether, &mut self.present, &mut self.dim, &mut self.world_mix] {
            moving |= t.progress() < 1.0;
            t.tick(dt_ms);
        }
        if self.presented.is_some() && self.present.progress() >= 1.0 && self.present.value() <= 0.0 {
            self.presented = None;
        }

        let decay = self.look.glide_damping.clamp(1e-6, 1.0).powf(dt);
        let tk = self.look.tether_stiffness.max(1.0);
        let parents: Vec<Vector3<f32>> = self.panes.iter().map(|p| p.pos.value()).collect();
        for i in 0..self.panes.len() {
            // Past the edge of reach a glide ends, and the spring swings the pane back.
            let bound = self.panes[i].glide.and_then(|_| {
                let at = self.panes[i].pos.value();
                let to = self.within_reach(i, at);
                ((to - at).magnitude() > 1e-3).then_some(to)
            });
            let stop = self.panes[i].glide.map(|v| self.rest_at(i, bound.unwrap_or(self.panes[i].pos.value() + v * dt)));
            let p = &mut self.panes[i];
            if p.held.is_some() {
                moving = true;
            } else if let Some(v) = p.glide {
                let mut to = p.pos.value() + v * dt;
                to.y = to.y.max(0.0);
                p.pos.place(to);
                let v = v * decay;
                if v.magnitude() < GLIDE_STOP || self.cut || bound.is_some() {
                    p.glide = None;
                    p.home = stop.unwrap_or(to);
                    p.pos.set_goal(p.home);
                    p.lift.goal = 0.0;
                } else {
                    p.glide = Some(v);
                }
                moving = true;
            }
            if let (Some((parent, offset)), None) = (p.tether, &p.held) {
                p.pos.set_goal(parents[parent] + offset);
                // Out of sight it keeps up at once, so it appears in its place.
                if self.cut || p.hidden { p.pos.snap() } else { moving |= p.pos.tick(tk, 2.0 * tk.sqrt(), dt) }
            } else if p.held.is_none() && p.glide.is_none() {
                if self.cut {
                    p.pos.snap();
                } else if p.soft {
                    let still = !p.pos.tick(arrange::TIDY_STIFFNESS, 2.0 * arrange::TIDY_STIFFNESS.sqrt(), dt);
                    p.soft = !still;
                    moving |= !still;
                } else {
                    moving |= p.pos.tick(k, c, dt);
                }
            }
            for s in [&mut p.lift, &mut p.fade, &mut p.turn, &mut p.clear] {
                if self.cut { s.snap() } else { moving |= s.tick(k, c, dt) }
            }
        }
        moving
    }

    fn placed(&self, i: usize) -> Placed {
        let p = &self.panes[i];
        let a = self.aether();
        let mut pos = p.pos.value();
        let (mut pitch, mut yaw) = (p.pitch, p.yaw + p.turn.value);
        let mut opacity = p.status.opacity() * p.fade.value.clamp(0.0, 1.0) * p.clear.value.clamp(0.0, 1.0);
        if let Some(r) = p.reveal {
            let e = ease_in_out(self.reveal());
            pos += Vector3::from(r.offset) * e;
            if r.land {
                pos.y -= p.home.y * e;
            }
            if r.recline {
                pitch += self.look.reveal_pitch * e;
            }
            yaw += r.yaw * e;
            if r.fade[1] > r.fade[0] {
                opacity *= ((self.reveal() - r.fade[0]) / (r.fade[1] - r.fade[0])).clamp(0.0, 1.0);
            }
        }
        pos.y += p.lift.value;
        // Aether lifts what stands on the floor; what floats, or stands under it as a label, stays.
        if p.home.y.abs() < 0.01 {
            pos.y += a * AETHER_LIFT * self.aether_lift * (0.6 + p.jitter);
        }
        pitch *= 1.0 - a;
        let forward = match &self.leaving {
            Some((k, back)) if *k == i => Some(back.value()),
            _ => (self.presented == Some(i)).then(|| self.present.value()),
        };
        if let Some(e) = forward {
            let e = e.clamp(0.0, 1.0);
            let front = self.front_of_camera(p);
            pos += (front.pos - pos) * e;
            pitch += (front.pitch - pitch) * e;
            yaw += (front.yaw - yaw) * e;
            opacity += (1.0 - opacity) * e;
        }
        let pose = self.pose();
        let d = (pos - Vector3::from(pose.eye)).magnitude();
        // The landing page's fog: full strength to 1.5 units, half strength 2.6 units further.
        let k = self.fog_reach;
        opacity *= (1.0 - (d - 1.5 * k) / (5.2 * k)).clamp(0.5, 1.0);
        // Past the chapter's last row, gone: the next row of the track stays out of the shot.
        opacity *= ((FAR * k - d) / (1.5 * k)).clamp(0.0, 1.0);
        Placed { pos, pitch, yaw, opacity }
    }

    fn front_of_camera(&self, p: &Pane) -> Placed {
        let pose = self.pose();
        let half = (pose.fovy.to_radians() / 2.0).tan();
        let fill = self.look.present_fill;
        let d = (p.size[1] / (fill * 2.0 * half)).max(p.size[0] / (fill * 2.0 * half * self.aspect()));
        let (vw, vh) = (self.viewport[0], self.viewport[1]);
        let dir = self.ray(vw * self.present_at[0], vh * self.present_at[1]).map(|r| r.1).unwrap_or(pose.forward());
        let centre = Vector3::from(pose.eye) + dir * (d / dir.dot(pose.forward()).max(0.1));
        let (pitch, yaw) = (pose.pitch, pose.yaw);
        let r = rotation(pitch, yaw);
        let pivot = r * Vector4::new(p.pivot[0] * p.size[0], p.pivot[1] * p.size[1], 0.0, 0.0);
        Placed { pos: centre + pivot.truncate(), pitch, yaw, opacity: 1.0 }
    }

    /// The pane's unit quad in the world.
    pub fn model(&self, i: usize) -> Matrix4<f32> {
        let p = &self.panes[i];
        let at = self.placed(i);
        Matrix4::from_translation(at.pos)
            * rotation(at.pitch, at.yaw)
            * Matrix4::from_nonuniform_scale(p.size[0], p.size[1], 1.0)
            * Matrix4::from_translation(Vector3::new(-p.pivot[0], -p.pivot[1], 0.0))
    }

    /// Whether the pane draws a shadow this frame.
    pub fn casts(&self, i: usize) -> bool {
        let p = &self.panes[i];
        p.casts && !p.hidden && p.clear.value > 0.5 && self.presented != Some(i) && (p.reveal.is_none_or(|r| r.fade[1] <= r.fade[0] || self.reveal() > r.fade[1] * 0.9))
    }

    /// Per pane, [`STRIDE`] floats: the element's CSS `matrix3d` (column-major, element px to
    /// viewport px), its opacity, its distance from the eye, and 1 if it can be drawn.
    pub fn export(&self) -> Vec<f32> {
        let eye = Vector3::from(self.pose().eye);
        let mut out = Vec::with_capacity(self.panes.len() * STRIDE);
        for (i, p) in self.panes.iter().enumerate() {
            let (m, in_front) = self.css(self.model(i), p.element);
            let at = self.placed(i);
            let m: &[f32; 16] = m.as_ref();
            out.extend_from_slice(m);
            out.push(if p.hidden { 0.0 } else { at.opacity });
            out.push((at.pos - eye).magnitude());
            out.push(if in_front && !p.hidden { 1.0 } else { 0.0 });
            out.push(0.0);
        }
        out
    }

    /// The CSS matrix taking an element of `element` px onto the unit quad `model`, and whether
    /// all of it is in front of the camera.
    fn css(&self, model: Matrix4<f32>, element: [f32; 2]) -> (Matrix4<f32>, bool) {
        let [vw, vh] = self.viewport;
        let mut screen = Matrix4::identity();
        screen.x.x = vw / 2.0;
        screen.y.y = -vh / 2.0;
        screen.w.x = vw / 2.0;
        screen.w.y = vh / 2.0;
        let [ew, eh] = element;
        let mut local = Matrix4::identity();
        local.x.x = 1.0 / ew;
        local.y.y = -1.0 / eh;
        local.w.x = -0.5;
        local.w.y = 0.5;
        let clip = self.view_proj() * model;
        let corners = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
        let in_front = corners.iter().all(|c| (clip * Vector4::new(c[0], c[1], 0.0, 1.0)).w > 0.06);
        let mut m = screen * clip * local;
        // The element's own z is always 0, so its z output is free: keep it the identity so
        // the matrix stays invertible and the browser can hit-test it.
        m.x.z = 0.0;
        m.y.z = 0.0;
        m.z = Vector4::new(0.0, 0.0, 1.0, 0.0);
        m.w.z = 0.0;
        (m, in_front)
    }

    /// A pane's position relative to the page's origin, which the console speaks in.
    pub fn local(&self, i: usize) -> Vector3<f32> {
        self.panes[i].home - self.origin
    }

    pub fn move_pane(&mut self, i: usize, local: Vector3<f32>) {
        let origin = self.origin;
        let Some(before) = self.place(i) else { return };
        self.remember(i, before);
        let p = &mut self.panes[i];
        p.home = origin + Vector3::new(local.x, local.y.max(0.0), local.z);
        let home = p.home.into();
        self.log(Event::Move(i, home));
        let p = &mut self.panes[i];
        p.minimized = false;
        p.glide = None;
        // A command puts it where it says, even out of reach.
        p.thrown = false;
        p.pos.set_goal(p.home);
    }

    pub fn report(&self) -> serde_json::Value {
        let mode = if self.is_aether() { "aether" } else { "strata" };
        serde_json::json!({
            "mode": mode,
            "windows": self.windows().enumerate().map(|(n, i)| {
                let p = &self.panes[i];
                let at = self.local(i);
                serde_json::json!({
                    "id": n + 1,
                    "title": p.title,
                    "status": format!("{:?}", p.status).to_lowercase(),
                    "position": [round3(at.x), round3(at.y), round3(at.z)],
                    "minimized": p.minimized,
                })
            }).collect::<Vec<_>>(),
            "presented": self.presented.and_then(|i| self.windows().position(|k| k == i)).map(|n| n + 1),
        })
    }

    /// The panes the console can see: the chapter's, as it numbers them from 1.
    pub fn windows(&self) -> impl Iterator<Item = usize> + '_ {
        self.panes.iter().enumerate().filter(|(_, p)| !p.hidden && p.chapter == self.group).map(|(i, _)| i)
    }

    /// Fades Tidewater in over the grid, or back out.
    pub fn set_tidewater(&mut self, on: bool) {
        self.tidewater = on;
        self.world_mix = Tween::new(self.world_mix.value(), self.ms(WORLD_FADE_MS), EASE_IN_OUT);
        self.world_mix.set(if on { 1.0 } else { 0.0 });
    }

    /// Turns the sky towards its hour the short way round the day; true while it turns.
    fn turn_sky(&mut self, dt: f32) -> bool {
        let goal = self.hour.unwrap_or(self.clock_hour).rem_euclid(24.0);
        let now = self.sky_hour.unwrap_or(goal);
        let left = (goal - now + 12.0).rem_euclid(24.0) - 12.0;
        let there = self.cut || self.sky_hour.is_none() || left.abs() < 0.004;
        self.sky_hour = Some(if there { goal } else { (now + left * (1.0 - (-dt * 7.0).exp())).rem_euclid(24.0) });
        !there
    }

    /// The sun's and moon's path as this viewport can show it: from beside the page's card to the
    /// right edge, and at noon just under the top.
    fn sky(&self) -> sky::Sky {
        let pose = self.rest;
        let half = (pose.fovy.to_radians() / 2.0).tan();
        let across = |at: f32| ((2.0 * at - 1.0) * half * self.aspect()).atan();
        let top = ((1.0 - pose.shift) * half).atan().max(0.05);
        let left = if self.present_at[0] > 0.5 { 0.48 } else { 0.1 };
        sky::sky_at(self.sky_hour.unwrap_or(self.clock_hour)).on_arc(across(left), across(0.95), top * 0.72)
    }

    /// How far Tidewater has faded in over the grid, 0..1.
    pub fn world_mix(&self) -> f32 {
        self.world_mix.value()
    }

    /// Tidewater as drawn this frame, if it shows at all.
    pub fn tidewater_frame(&self) -> Option<TidewaterFrame> {
        let opacity = self.world_mix.value();
        (opacity > 0.0).then(|| TidewaterFrame { sky: self.sky(), time: self.water_time, opacity, unit: WORLD_UNIT, water: WATER_LEVEL })
    }

    /// Per pane in `panes`: the CSS matrix of its reflection in Tidewater's water, and
    /// 1 if it can be drawn.
    pub fn mirrors(&self, panes: &[usize]) -> Vec<f32> {
        let flip = Matrix4::from_translation(Vector3::new(0.0, WATER_LEVEL, 0.0))
            * Matrix4::from_nonuniform_scale(1.0, -1.0, 1.0)
            * Matrix4::from_translation(Vector3::new(0.0, -WATER_LEVEL, 0.0));
        let mut out = Vec::with_capacity(panes.len() * 17);
        for &i in panes {
            let Some(p) = self.panes.get(i) else {
                out.extend([0.0; 17]);
                continue;
            };
            let (m, in_front) = self.css(flip * self.model(i), p.element);
            let m: &[f32; 16] = m.as_ref();
            out.extend_from_slice(m);
            out.push(if in_front && !p.hidden { 1.0 } else { 0.0 });
        }
        out
    }

    /// How pane `i`'s sound reaches the camera, worked out in the compositor's units.
    pub fn voice(&self, i: usize) -> Option<Voice> {
        if i >= self.panes.len() {
            return None;
        }
        let centre = (self.model(i) * Vector4::new(0.0, 0.0, 0.0, 1.0)).truncate();
        let pose = self.pose();
        Some(sound::voice(Vector3::from(pose.eye) / SITE_SCALE, pose.forward(), centre / SITE_SCALE))
    }

    pub fn goal_of(&self, i: usize) -> Vector3<f32> {
        self.panes[i].pos.goal()
    }
}

fn rotation(pitch: f32, yaw: f32) -> Matrix4<f32> {
    Matrix4::from_angle_y(Deg(yaw)) * Matrix4::from_angle_x(Deg(-pitch))
}

fn round3(v: f32) -> f64 {
    (v as f64 * 1000.0).round() / 1000.0
}

pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 2.0 * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(2) / 2.0 }
}

#[cfg(test)]
#[path = "tests/scene.rs"]
mod tests;

/// The pointer's speed over its last 100 ms of movement, or zero if it was held still before letting go.
fn release_velocity(samples: &[(f64, Vector3<f32>)], now_ms: f64) -> Vector3<f32> {
    let Some(&(last_t, last)) = samples.last() else { return Vector3::zero() };
    if now_ms - last_t > RELEASE_STILL_MS {
        return Vector3::zero();
    }
    // Pointer events arrive unevenly, so the window may hold one sample; the one before it still counts.
    let first = samples.iter().position(|(t, _)| last_t - t < 100.0).unwrap_or(0).min(samples.len().saturating_sub(2));
    let (t, p) = samples[first];
    if last_t - t < 8.0 {
        return Vector3::zero();
    }
    (last - p) / ((last_t - t) as f32 / 1000.0)
}
