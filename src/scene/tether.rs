//! Dialogs tethered to their parent window.

use std::collections::HashMap;

use cgmath::{InnerSpace, Quaternion, Rotation, Vector3, Zero};
use hecs::{Entity, World};

use crate::scene::animation::Tween;
use crate::scene::components::{Lift, Popup, Tethered, Transform, WaylandSurface};
use crate::scene::systems::{POPUP_LIFT, local_matrix};

/// How far in front of its parent a dialog floats, in world units.
pub const DIALOG_GAP: f32 = 0.08;
/// A dialog starts this big as it rises out of its parent.
pub const RISE_FROM: f32 = 0.5;
/// How fast a click on a modal dialog's parent pushes the dialog toward the viewer.
pub const NUDGE_SPEED: f32 = 1.2;
/// Parent chains longer than this are cut: smithay refuses loops, this is a backstop.
const MAX_LEVEL: u32 = 16;
/// Longest spring step; a long frame is split so a stiff tether cannot blow up.
const MAX_STEP_S: f32 = 1.0 / 120.0;
/// Further than this many parent widths away, a re-pinned dialog is pulled back in reach.
const MAX_SPOT: f32 = 2.0;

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
        let lift = world.get::<&Lift>(entity).map(|l| l.amount).unwrap_or(0.0);
        (surface.size.0 > 0 && surface.size.1 > 0).then(|| Self {
            translation: transform.translation + transform.rotation.rotate_vector(Vector3::unit_z()) * lift,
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

/// A critically damped spring toward `target`, so the dialog settles without overshoot.
pub fn spring_step(
    position: Vector3<f32>,
    velocity: Vector3<f32>,
    target: Vector3<f32>,
    stiffness: f32,
    dt: f32,
) -> (Vector3<f32>, Vector3<f32>) {
    let damping = 2.0 * stiffness.sqrt();
    let (mut position, mut velocity) = (position, velocity);
    let steps = (dt / MAX_STEP_S).ceil().max(1.0);
    let h = dt / steps;
    for _ in 0..steps as u32 {
        velocity += ((target - position) * stiffness - velocity * damping) * h;
        position += velocity * h;
    }
    (position, velocity)
}

pub(crate) fn scalar_spring_step(value: f32, velocity: f32, target: f32, stiffness: f32, dt: f32) -> (f32, f32) {
    let (p, v) = spring_step(Vector3::new(value, 0.0, 0.0), Vector3::new(velocity, 0.0, 0.0), Vector3::new(target, 0.0, 0.0), stiffness, dt);
    (p.x, v.x)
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
/// `held` dialogs (dragged, resized) are left where the user has them.
pub fn tether_dialogs(world: &mut World, dt_ms: f32, stiffness: Option<f32>, held: &[Entity]) {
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
                let (position, velocity) = spring_step(transform.translation, tethered.velocity, goal, k, dt);
                transform.translation = position;
                tethered.velocity = velocity;
                (tethered.grow, tethered.grow_velocity) =
                    scalar_spring_step(tethered.grow, tethered.grow_velocity, 1.0, k, dt);
            }
            Some(_) => {}
            None => {
                transform.translation = goal;
                tethered.velocity = Vector3::zero();
                tethered.grow = 1.0;
                tethered.grow_velocity = 0.0;
            }
        }
        transform.opacity = pose.opacity * rise_alpha(tethered.grow);
    }
}

/// Turns and sizes each dialog from its parent's final pose; runs once billboards are turned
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
mod tests {
    use super::*;
    use cgmath::{Deg, One, Rotation3};

    fn parent(rotation: Quaternion<f32>) -> ParentPose {
        ParentPose {
            translation: Vector3::new(0.3, -0.2, -1.0),
            rotation,
            scale: Vector3::new(0.8, 0.6, 1.0),
            size: (800, 600),
            opacity: 1.0,
        }
    }

    fn close(a: Vector3<f32>, b: Vector3<f32>) -> bool {
        (a - b).magnitude() < 1e-4
    }

    #[test]
    fn a_centred_dialog_floats_straight_out_of_its_parent() {
        let facing = parent(Quaternion::one());
        assert!(close(target(&facing, (0.0, 0.0), DIALOG_GAP), facing.translation + Vector3::new(0.0, 0.0, DIALOG_GAP)));

        // Reclined flat on the floor, the parent faces up: so does the gap.
        let reclined = parent(Quaternion::from_angle_x(Deg(-90.0)));
        let goal = target(&reclined, (0.0, 0.0), DIALOG_GAP);
        assert!(close(goal, reclined.translation + Vector3::new(0.0, DIALOG_GAP, 0.0)), "{goal:?}");

        // The top-right quarter of the face, a quarter of the window in from the centre.
        let corner = target(&facing, (0.25, 0.25), DIALOG_GAP);
        assert!(close(corner, facing.translation + Vector3::new(0.2, 0.15, DIALOG_GAP)), "{corner:?}");
    }

    #[test]
    fn re_pinning_finds_the_spot_a_target_came_from() {
        for rotation in [Quaternion::one(), Quaternion::from_angle_y(Deg(35.0)) * Quaternion::from_angle_x(Deg(-60.0))] {
            let pose = parent(rotation);
            for spot in [(0.0, 0.0), (0.4, -0.3), (-1.2, 0.9)] {
                let back = spot_of(&pose, target(&pose, spot, DIALOG_GAP));
                assert!((back.0 - spot.0).abs() < 1e-4 && (back.1 - spot.1).abs() < 1e-4, "{spot:?} -> {back:?}");
            }
        }
        let far = spot_of(&parent(Quaternion::one()), Vector3::new(40.0, 0.0, 0.0));
        assert_eq!(far.0, MAX_SPOT, "a dialog flung away is pinned back within reach");
    }

    #[test]
    fn a_dialog_shares_its_parents_pixel_size() {
        let pose = parent(Quaternion::one());
        let scale = dialog_scale(&pose, (400, 200), 1.0);
        assert!(close(scale, Vector3::new(0.4, 0.2, 1.0)), "{scale:?}");
        // A parent shown twice as big per pixel shows its dialog twice as big too.
        let doubled = ParentPose { scale: pose.scale * 2.0, ..pose };
        assert!(close(dialog_scale(&doubled, (400, 200), 1.0), Vector3::new(0.8, 0.4, 1.0)));
        assert!(close(dialog_scale(&pose, (400, 200), RISE_FROM), Vector3::new(0.2, 0.1, 1.0)));
    }

    #[test]
    fn the_tether_settles_without_overshoot() {
        let goal = Vector3::new(1.0, 0.0, 0.0);
        let (mut position, mut velocity) = (Vector3::zero(), Vector3::zero());
        let mut furthest: f32 = 0.0;
        for _ in 0..120 {
            (position, velocity) = spring_step(position, velocity, goal, 160.0, 1.0 / 60.0);
            furthest = furthest.max(position.x);
        }
        assert!((position - goal).magnitude() < 1e-3, "{position:?}");
        assert!(furthest <= 1.0 + 1e-3, "overshot to {furthest}");
        // A stalled 50 ms frame on a very stiff tether still lands, rather than exploding.
        let (stiff, _) = spring_step(Vector3::zero(), Vector3::zero(), goal, 5000.0, 0.05);
        assert!(stiff.x.is_finite() && stiff.x <= 1.0 + 1e-3, "{stiff:?}");
    }

    #[test]
    fn a_dialog_clears_its_parents_menus() {
        assert_eq!(gap_for(None), DIALOG_GAP);
        assert_eq!(gap_for(Some(0)), DIALOG_GAP);
        let deep = gap_for(Some(6));
        assert!(deep > 7.0 * POPUP_LIFT, "{deep} must be in front of a 7th-level menu");
    }

    #[test]
    fn dialogs_are_posed_parents_first() {
        let mut world = World::new();
        let [window, dialog, nested, other] = [(); 4].map(|_| world.spawn(()));
        let parents = HashMap::from([(nested, dialog), (dialog, window), (other, window)]);
        let ordered = by_level(&parents);
        let level = |e| ordered.iter().find(|(d, ..)| *d == e).map(|(.., l)| *l);
        assert_eq!(level(dialog), Some(1));
        assert_eq!(level(other), Some(1));
        assert_eq!(level(nested), Some(2));
        let at = |e| ordered.iter().position(|(d, ..)| *d == e).unwrap();
        assert!(at(dialog) < at(nested));

        // A cycle that slipped through still ends.
        let a = world.spawn(());
        let b = world.spawn(());
        let looped = by_level(&HashMap::from([(a, b), (b, a)]));
        assert!(looped.iter().all(|(.., l)| *l <= MAX_LEVEL));
    }
}
