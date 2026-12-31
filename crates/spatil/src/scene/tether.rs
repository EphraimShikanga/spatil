//! Dialogs tethered to their parent window.

use std::collections::HashMap;

use cgmath::{InnerSpace, Quaternion, Rotation, Vector3, Zero};
use hecs::{Entity, World};
use spatil_world::spring::{critical_spring_step, critical_spring_step_scalar};

use crate::scene::animation::Tween;
use crate::scene::components::{Give, Popup, Tethered, Transform, WaylandSurface};
use crate::scene::systems::{POPUP_LIFT, local_matrix};

/// How far in front of its parent a dialog floats, in world units.
pub const DIALOG_GAP: f32 = 0.08;
/// A dialog starts this big as it rises out of its parent.
pub const RISE_FROM: f32 = 0.5;
/// How fast a click on a modal dialog's parent pushes the dialog toward the viewer.
pub const NUDGE_SPEED: f32 = 1.2;
/// Parent chains longer than this are cut: smithay refuses loops, this is a backstop.
const MAX_LEVEL: u32 = 16;
/// Further than this many parent widths away, a re-pinned dialog is pulled back in reach.
const MAX_SPOT: f32 = 2.0;
/// As near its place as can be seen, in world units, and as slow, per second.
const NEAR: f32 = 1e-4;
const SLOW: f32 = 1e-3;

#[derive(Debug, Clone, Copy)]
pub struct ParentPose {
    pub translation: Vector3<f32>,
    pub rotation: Quaternion<f32>,
    pub scale: Vector3<f32>,
    pub size: (u32, u32),
    pub opacity: f32,
}

impl ParentPose {
    fn of(world: &World, entity: Entity) -> Option<Self> {
        let transform = world.get::<&Transform>(entity).ok()?;
        let surface = world.get::<&WaylandSurface>(entity).ok()?;
        let give = world.get::<&Give>(entity).map_or(Vector3::zero(), |g| g.offset);
        (surface.size.0 > 0 && surface.size.1 > 0).then(|| Self {
            translation: transform.translation + give,
            rotation: transform.rotation,
            scale: transform.scale,
            size: surface.size,
            opacity: transform.opacity,
        })
    }

    pub fn normal(&self) -> Vector3<f32> {
        self.rotation.rotate_vector(Vector3::unit_z())
    }

    pub fn units_per_px(&self) -> f32 {
        self.scale.x / self.size.0.max(1) as f32
    }
}

/// In front of the parent's deepest menu, never closer than `DIALOG_GAP`.
pub fn gap_for(deepest_menu: Option<u32>) -> f32 {
    match deepest_menu {
        Some(depth) => DIALOG_GAP.max((depth + 2) as f32 * POPUP_LIFT),
        None => DIALOG_GAP,
    }
}

pub fn target(parent: &ParentPose, spot: (f32, f32), gap: f32) -> Vector3<f32> {
    let local = Vector3::new(spot.0 * parent.scale.x, spot.1 * parent.scale.y, gap);
    parent.translation + parent.rotation.rotate_vector(local)
}

/// The spot on the parent's face a world position sits over: the inverse of `target`.
pub fn spot_of(parent: &ParentPose, position: Vector3<f32>) -> (f32, f32) {
    let local = parent.rotation.invert().rotate_vector(position - parent.translation);
    let fraction = |v: f32, extent: f32| if extent.abs() < 1e-6 { 0.0 } else { (v / extent).clamp(-MAX_SPOT, MAX_SPOT) };
    (fraction(local.x, parent.scale.x), fraction(local.y, parent.scale.y))
}

/// The dialog's pixels at the parent's world units per pixel.
pub fn dialog_scale(parent: &ParentPose, size: (u32, u32), grow: f32) -> Vector3<f32> {
    let unit = parent.units_per_px() * grow;
    Vector3::new(size.0 as f32 * unit, size.1 as f32 * unit, 1.0)
}

/// Fades in over the second half of the rise.
fn rise_alpha(grow: f32) -> f32 {
    ((grow - RISE_FROM) / (1.0 - RISE_FROM)).clamp(0.0, 1.0)
}

fn deepest_menus(world: &World) -> HashMap<Entity, u32> {
    let mut deepest = HashMap::new();
    for (_, popup) in world.query::<&Popup>().iter().filter(|(_, popup)| popup.sub.is_none()) {
        let entry = deepest.entry(popup.root).or_insert(popup.depth);
        *entry = (*entry).max(popup.depth);
    }
    deepest
}

/// Dialogs in parent-before-child order, with their level.
fn dialogs_by_level(world: &World) -> Vec<(Entity, Entity, u32)> {
    let parents: HashMap<Entity, Entity> = world
        .query::<(&Tethered, &WaylandSurface)>()
        .without::<&Tween>()
        .iter()
        .filter(|(_, (_, s))| !s.closing)
        .map(|(entity, (t, _))| (entity, t.parent))
        .collect();
    by_level(&parents)
}

/// `(dialog, parent, level)` sorted so every parent comes before its dialogs.
pub fn by_level(parents: &HashMap<Entity, Entity>) -> Vec<(Entity, Entity, u32)> {
    let mut dialogs: Vec<(Entity, Entity, u32)> = parents
        .iter()
        .map(|(&entity, &parent)| {
            let mut level = 1;
            let mut up = parent;
            while let Some(&next) = parents.get(&up) {
                level += 1;
                up = next;
                if level >= MAX_LEVEL {
                    break;
                }
            }
            (entity, parent, level)
        })
        .collect();
    dialogs.sort_by_key(|&(_, _, level)| level);
    dialogs
}

/// Pulls every dialog toward its spot, after the windows have moved. `None` stiffness is rigid;
/// `held` dialogs (dragged, resized) are left where the user has them. True: one is not there yet.
pub fn tether_dialogs(world: &mut World, dt_ms: f32, stiffness: Option<f32>, held: &[Entity]) -> bool {
    let mut follows = false;
    let dt = dt_ms / 1000.0;
    let deepest = deepest_menus(world);
    for (entity, parent, level) in dialogs_by_level(world) {
        let Some(pose) = ParentPose::of(world, parent) else {
            continue;
        };
        let gap = gap_for(deepest.get(&parent).copied());
        let Ok((tethered, transform)) = world.query_one_mut::<(&mut Tethered, &mut Transform)>(entity) else {
            continue;
        };
        tethered.level = level;
        if held.contains(&entity) {
            tethered.velocity = Vector3::zero();
            continue;
        }
        let goal = target(&pose, tethered.spot, gap);
        match stiffness {
            Some(k) if dt > 0.0 => {
                let (position, velocity) = critical_spring_step(transform.translation, tethered.velocity, goal, k, dt);
                transform.translation = position;
                tethered.velocity = velocity;
                (tethered.grow, tethered.grow_velocity) =
                    critical_spring_step_scalar(tethered.grow, tethered.grow_velocity, 1.0, k, dt);
                let there = (position - goal).magnitude() < NEAR && velocity.magnitude() < SLOW;
                let grown = (tethered.grow - 1.0).abs() < NEAR && tethered.grow_velocity.abs() < SLOW;
                if there && grown {
                    transform.translation = goal;
                    (tethered.velocity, tethered.grow, tethered.grow_velocity) = (Vector3::zero(), 1.0, 0.0);
                }
                follows |= !(there && grown);
            }
            Some(_) => follows = true,
            None => {
                transform.translation = goal;
                tethered.velocity = Vector3::zero();
                tethered.grow = 1.0;
                tethered.grow_velocity = 0.0;
            }
        }
        transform.opacity = pose.opacity * rise_alpha(tethered.grow);
    }
    follows
}

/// Turns and sizes each dialog from its parent's final pose; runs once windows are posed
/// and before popups are placed, so a dialog's menus ride it without a frame's lag.
pub fn pose_dialogs(world: &mut World) {
    for (entity, parent, _) in dialogs_by_level(world) {
        let Some(pose) = ParentPose::of(world, parent) else {
            continue;
        };
        let Ok((tethered, surface, transform)) = world.query_one_mut::<(&Tethered, &WaylandSurface, &mut Transform)>(entity) else {
            continue;
        };
        transform.rotation = pose.rotation;
        if surface.size.0 > 0 && surface.size.1 > 0 {
            transform.scale = dialog_scale(&pose, surface.size, tethered.grow);
        }
        transform.world_matrix = local_matrix(transform);
    }
}

/// A newly shown dialog starts flat on its parent's face, small and clear.
pub fn rise_start(world: &mut World, entity: Entity) {
    let Some(parent) = world.get::<&Tethered>(entity).ok().map(|t| t.parent) else {
        return;
    };
    let Some(pose) = ParentPose::of(world, parent) else {
        return;
    };
    if let Ok((tethered, transform)) = world.query_one_mut::<(&mut Tethered, &mut Transform)>(entity) {
        transform.translation = target(&pose, tethered.spot, POPUP_LIFT);
        transform.rotation = pose.rotation;
        transform.opacity = 0.0;
        tethered.velocity = Vector3::zero();
        tethered.grow = RISE_FROM;
        tethered.grow_velocity = 0.0;
    }
}

/// Where `entity` sits over `parent`'s face now, if the parent can be measured.
pub fn spot_now(world: &World, entity: Entity, parent: Entity) -> Option<(f32, f32)> {
    let pose = ParentPose::of(world, parent)?;
    let position = world.get::<&Transform>(entity).ok()?.translation;
    Some(spot_of(&pose, position))
}

/// A push toward the viewer that the tether springs back.
pub fn nudge(world: &mut World, entity: Entity) {
    let Some(parent) = world.get::<&Tethered>(entity).ok().map(|t| t.parent) else {
        return;
    };
    let Some(normal) = ParentPose::of(world, parent).map(|p| p.normal()) else {
        return;
    };
    if let Ok(mut tethered) = world.get::<&mut Tethered>(entity) {
        tethered.velocity += normal.normalize() * NUDGE_SPEED;
    }
}

#[cfg(test)]
#[path = "../tests/scene/tether.rs"]
mod tests;
