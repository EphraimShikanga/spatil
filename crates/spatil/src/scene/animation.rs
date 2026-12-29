use cgmath::{InnerSpace, Quaternion, Vector3};
use hecs::{Entity, Without, World};
use smithay::reexports::wayland_server::backend::ObjectId;
use spatil_config::SceneMode;
use spatil_world::animation::{Easing, Physics};

use crate::scene::components::{Spring, Transform, Velocity, WaylandSurface};

/// Below these a throw has visually stopped.
const REST_SPEED: f32 = 1e-3;
const REST_OFFSET: f32 = 1e-3;
/// How fast a window turns to face the way it should, per second.
const TURN_RATE: f32 = 12.0;

#[derive(Debug, Clone, Copy)]
pub struct AnimSnapshot {
    pub translation: Vector3<f32>,
    pub rotation: Quaternion<f32>,
    pub scale: Vector3<f32>,
    pub opacity: f32,
}

impl AnimSnapshot {
    pub fn of(t: &Transform) -> Self {
        Self {
            translation: t.translation,
            rotation: t.rotation,
            scale: t.scale,
            opacity: t.opacity,
        }
    }

    pub fn apply_to(&self, t: &mut Transform) {
        t.translation = self.translation;
        t.rotation = self.rotation;
        t.scale = self.scale;
        t.opacity = self.opacity;
    }

    /// The same place, before it has faded in or after it has faded out.
    pub fn unseen(&self) -> Self {
        Self { opacity: 0.0, ..*self }
    }

    /// Whether going to `other` would move nothing.
    pub fn is_at(&self, other: &Self) -> bool {
        const NEAR: f32 = 1e-3;
        (self.translation - other.translation).magnitude() < NEAR
            && (self.scale - other.scale).magnitude() < NEAR
            && self.rotation.dot(other.rotation).abs() > 1.0 - 1e-6
    }

    fn lerp(&self, other: &Self, k: f32) -> Self {
        Self {
            translation: self.translation + (other.translation - self.translation) * k,
            rotation: self.rotation.slerp(other.rotation, k),
            scale: self.scale + (other.scale - self.scale) * k,
            opacity: self.opacity + (other.opacity - self.opacity) * k,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum OnComplete {
    Remove,
    Despawn,
}

pub struct Tween {
    pub start: AnimSnapshot,
    pub end: AnimSnapshot,
    pub elapsed: f32,
    pub duration_ms: f32,
    pub easing: Easing,
    pub on_complete: OnComplete,
}

impl Tween {
    pub fn new(start: AnimSnapshot, end: AnimSnapshot, duration_ms: f32, easing: Easing, on_complete: OnComplete) -> Self {
        Self { start, end, elapsed: 0.0, duration_ms: duration_ms.max(1.0), easing, on_complete }
    }

    /// Its end has moved. One that only fades stays in place, and goes along.
    pub fn follow(&mut self, translation: Vector3<f32>, rotation: Quaternion<f32>) {
        if self.start.is_at(&self.end) {
            (self.start.translation, self.start.rotation) = (translation, rotation);
        }
        (self.end.translation, self.end.rotation) = (translation, rotation);
    }
}

pub fn update(world: &mut World, dt_ms: f32) -> Vec<ObjectId> {
    let mut remove = Vec::new();
    let mut despawn = Vec::new();
    for (entity, (transform, tween)) in world.query_mut::<(&mut Transform, &mut Tween)>() {
        tween.elapsed += dt_ms;
        let raw = (tween.elapsed / tween.duration_ms).clamp(0.0, 1.0);
        let k = tween.easing.apply(raw);
        tween.start.lerp(&tween.end, k).apply_to(transform);
        if raw >= 1.0 {
            match tween.on_complete {
                OnComplete::Remove => remove.push(entity),
                OnComplete::Despawn => despawn.push(entity),
            }
        }
    }

    for e in remove {
        let _ = world.remove_one::<Tween>(e);
    }
    let mut removed_ids = Vec::new();
    for e in despawn {
        if let Ok(surface) = world.get::<&WaylandSurface>(e) {
            removed_ids.push(surface.id.clone());
        }
        let _ = world.despawn(e);
    }
    removed_ids
}

pub fn integrate(world: &mut World, dt_ms: f32, physics: Physics) {
    let dt = dt_ms / 1000.0;
    if dt <= 0.0 {
        return;
    }
    let decay = physics.damping.clamp(1e-6, 1.0).powf(dt);

    let mut at_rest = Vec::new();
    for (entity, (transform, velocity, spring)) in
        world.query_mut::<Without<(&mut Transform, &mut Velocity, &Spring), &Tween>>()
    {
        let offset = spring.anchor - transform.translation;
        velocity.linear += (offset * spring.stiffness - velocity.linear * spring.damping) * dt;
        let mut settled = offset.magnitude() < REST_OFFSET;
        if let Some(facing) = spring.facing {
            transform.rotation = transform.rotation.slerp(facing, 1.0 - (-TURN_RATE * dt).exp());
            settled &= transform.rotation.dot(facing).abs() > 1.0 - 1e-6;
        }
        if let Some(size) = spring.size {
            transform.scale += (size - transform.scale) * (1.0 - (-TURN_RATE * dt).exp());
            settled &= (transform.scale - size).magnitude() < REST_OFFSET;
        }
        transform.translation += velocity.linear * dt;
        velocity.linear *= decay;
        if settled && velocity.linear.magnitude() < REST_SPEED {
            transform.translation = spring.anchor;
            transform.rotation = spring.facing.unwrap_or(transform.rotation);
            transform.scale = spring.size.unwrap_or(transform.scale);
            at_rest.push(entity);
        }
    }

    for entity in at_rest {
        let _ = world.remove_one::<Velocity>(entity);
        let _ = world.remove_one::<Spring>(entity);
    }
}

/// Where a window is headed rather than where it is this frame: the end of its tween, or
/// its spring's anchor. A pose saved to return to must be this, or interrupting an
/// animation saves a point part-way and the window creeps on every round trip.
pub fn resting_pose(world: &World, entity: Entity) -> Option<AnimSnapshot> {
    if let Ok(tween) = world.get::<&Tween>(entity) {
        return Some(tween.end);
    }
    let mut pose = AnimSnapshot::of(&*world.get::<&Transform>(entity).ok()?);
    if let Ok(spring) = world.get::<&Spring>(entity) {
        pose.translation = spring.anchor;
        pose.rotation = spring.facing.unwrap_or(pose.rotation);
        pose.scale = spring.size.unwrap_or(pose.scale);
    }
    Some(pose)
}

pub fn open_start(mode: SceneMode, resting: &AnimSnapshot) -> AnimSnapshot {
    let mut s = *resting;
    s.opacity = 0.0;
    match mode {
        SceneMode::Aether => {
            s.scale = resting.scale * 0.8;
            s.translation -= facing(resting) * 0.4;
        }
        SceneMode::Strata => {
            s.rotation = laid_back(resting);
        }
    }
    s
}

pub fn close_end(mode: SceneMode, resting: &AnimSnapshot) -> AnimSnapshot {
    let mut s = *resting;
    s.opacity = 0.0;
    match mode {
        SceneMode::Aether => {
            s.scale = resting.scale * 0.85;
            s.translation -= facing(resting) * 0.6;
        }
        SceneMode::Strata => {
            s.scale = resting.scale * 0.9;
            s.rotation = laid_back(resting);
        }
    }
    s
}

fn facing(pose: &AnimSnapshot) -> Vector3<f32> {
    pose.rotation * Vector3::unit_z()
}

/// Tipped onto its back.
fn laid_back(pose: &AnimSnapshot) -> Quaternion<f32> {
    use cgmath::{Deg, Rotation3};
    pose.rotation * Quaternion::from_angle_x(Deg(-90.0))
}

pub struct SceneTransition {
    pub from: SceneMode,
    pub to: SceneMode,
    pub elapsed_ms: f32,
    pub duration_ms: f32,
    pub easing: Easing,
    pub active: bool,
}

impl SceneTransition {
    pub fn idle() -> Self {
        Self {
            from: SceneMode::Strata,
            to: SceneMode::Strata,
            elapsed_ms: 0.0,
            duration_ms: 1.0,
            easing: Easing::EaseOutExpo,
            active: false,
        }
    }

    pub fn start(&mut self, from: SceneMode, to: SceneMode, duration_ms: f32) {
        self.from = from;
        self.to = to;
        self.elapsed_ms = 0.0;
        self.duration_ms = duration_ms.max(1.0);
        self.easing = Easing::EaseOutExpo;
        self.active = true;
    }

    pub fn tick(&mut self, dt_ms: f32) {
        if self.active {
            self.elapsed_ms += dt_ms;
            if self.elapsed_ms >= self.duration_ms {
                self.active = false;
            }
        }
    }

    pub fn eased(&self) -> f32 {
        self.easing.apply(self.elapsed_ms / self.duration_ms)
    }
}

pub fn tween_entity(
    world: &mut World,
    entity: Entity,
    start: AnimSnapshot,
    end: AnimSnapshot,
    duration_ms: f32,
    easing: Easing,
    on_complete: OnComplete,
) {
    let _ = world.remove_one::<Velocity>(entity);
    let _ = world.remove_one::<Spring>(entity);
    let _ = world.insert_one(entity, Tween::new(start, end, duration_ms, easing, on_complete));
}

#[cfg(test)]
#[path = "../tests/scene/animation.rs"]
mod tests;
