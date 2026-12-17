use std::collections::HashMap;
use std::time::Duration;

use cgmath::{Matrix4, Quaternion, Vector3};
use hecs::{Entity, World};
use spatil_config::Direction;

use crate::renderer::pipeline::Camera;
use crate::scene::WORLD_SCALE;
use crate::scene::animation::Tween;
use crate::scene::components::{Billboard, Lift, Minimized, Parent, Popup, Tethered, Transform, WaylandSurface};
use crate::scene::mode::billboard_rotation;

pub const POPUP_LIFT: f32 = 0.02;

pub fn strata_window_placement(window_id: u32) -> Vector3<f32> {
    const COLS: u32 = 3;
    const SPACING_X: f32 = 0.9;
    const ROW_UP: f32 = 0.5;
    const ROW_BACK: f32 = 0.6;
    let index = window_id.saturating_sub(1);
    let col = (index % COLS) as f32;
    let row = (index / COLS) as f32;
    let x = (col - (COLS as f32 - 1.0) / 2.0) * SPACING_X;
    Vector3::new(x, row * ROW_UP, -row * ROW_BACK)
}

pub fn aether_window_placement(window_id: u32, z_layer_gap: f32) -> Vector3<f32> {
    const COLS: u32 = 3;
    const SPACING: f32 = 0.9;
    let index = window_id.saturating_sub(1);
    let col = (index % COLS) as f32;
    let row = (index / COLS) as f32;
    let x = (col - (COLS as f32 - 1.0) / 2.0) * SPACING;
    let y = -row * SPACING;
    let z = -(index as f32) * z_layer_gap;
    Vector3::new(x, y, z)
}

pub fn update_map_visibility(
    world: &mut World,
    has_ipc_clients: bool,
    map_timeout: Duration,
) -> Vec<Entity> {
    let mut revealed = Vec::new();
    for (entity, surface) in world.query_mut::<&mut WaylandSurface>() {
        if surface.visible {
            continue;
        }
        let Some(committed_at) = surface.committed_at else {
            continue;
        };
        if !has_ipc_clients || committed_at.elapsed() >= map_timeout {
            surface.visible = true;
            revealed.push(entity);
        }
    }
    revealed
}

/// The visible window nearest `from` in `direction`, judged on the view plane.
pub fn focus_in_direction(
    world: &World,
    camera: &Camera,
    from: Entity,
    direction: Direction,
) -> Option<Entity> {
    let Ok(origin) = world.get::<&Transform>(from).map(|t| t.translation) else {
        return None;
    };
    let view = camera.build_view_matrix();
    let project = |p: Vector3<f32>| {
        let v = view * p.extend(1.0);
        (v.x, v.y)
    };

    let candidates: Vec<_> = world
        .query::<(&Transform, &WaylandSurface, Option<&Popup>, Option<&Minimized>)>()
        .without::<&Tethered>()
        .iter()
        .filter(|(entity, (_, surface, popup, minimized))| {
            *entity != from && surface.visible && !surface.closing && popup.is_none() && minimized.is_none()
        })
        .map(|(entity, (transform, ..))| (entity, project(transform.translation)))
        .collect();

    pick_in_direction(project(origin), &candidates, direction)
}

fn pick_in_direction(
    origin: (f32, f32),
    candidates: &[(Entity, (f32, f32))],
    direction: Direction,
) -> Option<Entity> {
    /// How many times more a unit sideways costs than a unit ahead.
    const OFF_AXIS_PENALTY: f32 = 2.0;
    /// Roughly a 70-degree cone: anything wider is not in that direction at all.
    const MIN_ALIGNMENT: f32 = 0.3;

    let (ox, oy) = origin;
    let (dx, dy) = direction.screen_step();

    let mut forward: Option<(f32, Entity)> = None;
    let mut wrapped: Option<(f32, Entity)> = None;
    for &(entity, (x, y)) in candidates {
        let (rx, ry) = (x - ox, y - oy);
        let distance = (rx * rx + ry * ry).sqrt();
        if distance < 1e-4 {
            continue;
        }
        // The axis is a unit vector, so the dot is the signed distance along it and
        // the cross magnitude the distance across
        let along = rx * dx + ry * dy;
        let across = (rx * dy - ry * dx).abs();
        let alignment = along / distance;
        if alignment > MIN_ALIGNMENT {
            let score = along + across * OFF_AXIS_PENALTY;
            if forward.is_none_or(|(best, _)| score < best) {
                forward = Some((score, entity));
            }
        } else if alignment < -MIN_ALIGNMENT && wrapped.is_none_or(|(best, _)| -along > best) {
            wrapped = Some((-along, entity));
        }
    }

    forward.or(wrapped).map(|(_, entity)| entity)
}

pub(crate) fn local_matrix(transform: &Transform) -> Matrix4<f32> {
    let translation = Matrix4::from_translation(transform.translation);
    let rotation = Matrix4::from(transform.rotation);
    let scale = Matrix4::from_nonuniform_scale(
        transform.scale.x,
        transform.scale.y,
        transform.scale.z,
    );
    translation * rotation * scale
}

fn popup_pose(
    root_translation: Vector3<f32>,
    root_rotation: Quaternion<f32>,
    root_scale: Vector3<f32>,
    root_size: (u32, u32),
    size: (u32, u32),
    offset: (i32, i32),
    layer: f32,
) -> Option<(Vector3<f32>, Vector3<f32>)> {
    if root_size.0 == 0 || root_size.1 == 0 || size.0 == 0 || size.1 == 0 {
        return None;
    }
    let (root_w, root_h) = (root_size.0 as f32, root_size.1 as f32);
    let fx = (offset.0 as f32 + size.0 as f32 / 2.0) / root_w - 0.5;
    let fy = 0.5 - (offset.1 as f32 + size.1 as f32 / 2.0) / root_h;
    let magnification = root_scale.x * WORLD_SCALE / root_w;
    let local = Vector3::new(
        fx * root_scale.x,
        fy * root_scale.y,
        layer * POPUP_LIFT,
    );
    Some((
        root_translation + root_rotation * local,
        Vector3::new(
            size.0 as f32 / WORLD_SCALE * magnification,
            size.1 as f32 / WORLD_SCALE * magnification,
            1.0,
        ),
    ))
}

fn pose_popups(world: &mut World) {
    type Root = (Vector3<f32>, Quaternion<f32>, Vector3<f32>, (u32, u32), f32, bool);
    let roots: HashMap<Entity, Root> = world
        .query::<(&Transform, &WaylandSurface)>()
        .without::<&Popup>()
        .iter()
        .map(|(entity, (t, s))| {
            // The world matrix's translation, so a lifted window carries its popups up too.
            let lifted = t.world_matrix.w.truncate();
            (entity, (lifted, t.rotation, t.scale, s.size, t.opacity, s.visible))
        })
        .collect();

    let popups: Vec<_> = world
        .query::<(&Popup, &WaylandSurface)>()
        .iter()
        .map(|(entity, (popup, surface))| {
            (entity, popup.root, popup.layer(), popup.offset, surface.size, popup.sub.is_some())
        })
        .collect();

    for (entity, root, layer, offset, size, sub) in popups {
        let Some(&(root_pos, root_rot, root_scale, root_size, root_opacity, root_visible)) = roots.get(&root)
        else {
            continue;
        };
        // A subsurface arrives with its window's first buffer, before the window is shown.
        if sub && let Ok(surface) = world.query_one_mut::<&mut WaylandSurface>(entity) {
            surface.visible = root_visible;
        }
        let Some((translation, scale)) = popup_pose(
            root_pos, root_rot, root_scale, root_size, size, offset, layer,
        ) else {
            continue;
        };

        let Ok(transform) = world.query_one_mut::<&mut Transform>(entity) else {
            continue;
        };
        transform.translation = translation;
        transform.rotation = root_rot;
        transform.scale = scale;
        transform.opacity = root_opacity;
        let matrix = local_matrix(transform);
        transform.world_matrix = matrix;
    }
}

pub fn update_world_matrices(world: &mut World, camera: &Camera) {
    let facing = billboard_rotation(camera.eye, camera.target);

    // First pass: Compute local matrices
    for (_entity, (transform, billboard, tween, lift)) in
        world.query_mut::<(&mut Transform, Option<&Billboard>, Option<&Tween>, Option<&Lift>)>()
    {
        if billboard.is_some() && tween.is_none() {
            transform.rotation = facing;
        }
        let mut matrix = local_matrix(transform);
        if let Some(lift) = lift {
            let normal = transform.rotation * Vector3::unit_z();
            matrix = Matrix4::from_translation(normal * lift.amount) * matrix;
        }
        transform.world_matrix = matrix;
    }

    crate::scene::tether::pose_dialogs(world);
    pose_popups(world);

    // Second pass: Apply parent transforms
    // Collect updates first to avoid multiple mutable borrows
    let mut updates = Vec::new();
    for (entity, (transform, parent)) in world.query::<(&Transform, &Parent)>().iter() {
        if let Ok(parent_transform) = world.get::<&Transform>(parent.entity) {
            // Child's world matrix = Parent's world matrix * Child's local matrix
            let new_world_matrix = parent_transform.world_matrix * transform.world_matrix;
            updates.push((entity, new_world_matrix));
        }
    }

    // Apply updates
    for (entity, new_world_matrix) in updates {
        if let Ok(transform) = world.query_one_mut::<&mut Transform>(entity) {
            transform.world_matrix = new_world_matrix;
        }
    }
}

#[cfg(test)]
#[path = "../tests/scene/systems.rs"]
mod tests;
