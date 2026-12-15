//! Maximize and minimize: window states that are neither presentation nor modal.

use cgmath::{Quaternion, Vector3, Zero};
use hecs::Entity;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::input::resize::{WindowPlane, window_geometry};
use crate::scene::WORLD_SCALE;
use crate::scene::animation::{AnimSnapshot, Tween};
use crate::scene::components::{
    Billboard, Maximized, Minimized, Presentation, Spring, Transform, Velocity, WaylandSurface,
    WindowState,
};
use crate::state::SpatilState;

/// Where the window's centre goes so its geometry's centre (not its buffer's, which may
/// carry a CSD shadow) lands on `target`.
pub fn geometry_centred(
    target: Vector3<f32>,
    rotation: Quaternion<f32>,
    buffer: (u32, u32),
    geometry: smithay::utils::Rectangle<i32, smithay::utils::Logical>,
) -> Vector3<f32> {
    let plane = WindowPlane { rotation, units_per_px: (1.0 / WORLD_SCALE, 1.0 / WORLD_SCALE) };
    let middle = (
        geometry.loc.x as f32 + geometry.size.w as f32 / 2.0,
        geometry.loc.y as f32 + geometry.size.h as f32 / 2.0,
    );
    plane.centre_for(target, (buffer.0 as f32, buffer.1 as f32), middle)
}

impl SpatilState {
    pub fn is_maximized(&self, entity: Entity) -> bool {
        self.world.satisfies::<&Maximized>(entity).unwrap_or(false)
    }

    fn is_raised(&self, entity: Entity) -> bool {
        self.world
            .get::<&Presentation>(entity)
            .is_ok_and(|p| p.state != WindowState::Ambient)
    }

    fn geometry_size(&self, entity: Entity, toplevel: &ToplevelSurface) -> (i32, i32) {
        let buffer = self.world.get::<&WaylandSurface>(entity).map(|s| s.size).unwrap_or((0, 0));
        if buffer.0 == 0 || buffer.1 == 0 {
            return self.configured_size(toplevel);
        }
        let geometry = window_geometry(toplevel.wl_surface(), buffer);
        (geometry.size.w, geometry.size.h)
    }

    pub fn maximize_window(&mut self, entity: Entity) {
        let Some(toplevel) = self.toplevel_for(entity) else {
            return;
        };
        // A raised window is posed by its presentation; the client is still owed a configure.
        if self.is_raised(entity) {
            toplevel.send_configure();
            return;
        }
        if !self.is_maximized(entity) {
            let Ok(pose) = self.world.get::<&Transform>(entity).map(|t| AnimSnapshot::of(&t)) else {
                return;
            };
            let size = self.geometry_size(entity, &toplevel);
            let camera = self.wgpu_state.camera_controller.pose();
            let _ = self.world.insert_one(
                entity,
                Maximized {
                    size,
                    pose,
                    camera,
                    centre: pose.translation,
                    rotation: pose.rotation,
                },
            );
        }
        self.fit_maximized(entity, &toplevel);
        self.focus_entity(entity);
    }

    fn fit_maximized(&mut self, entity: Entity, toplevel: &ToplevelSurface) {
        let (w, h) = (self.wgpu_state.width.max(1) as i32, self.wgpu_state.height.max(1) as i32);
        toplevel.with_pending_state(|state| {
            state.size = Some((w, h).into());
            state.states.set(xdg_toplevel::State::Maximized);
        });
        toplevel.send_configure();

        let mode = self.config.scene_graph.scene_mode();
        // One buffer pixel per screen pixel: the view is exactly the screen's height deep.
        let centre = self.wgpu_state.fit_placement(mode, h as f32 / WORLD_SCALE, 1.0);
        let rotation = self.wgpu_state.facing_rotation(mode);
        if let Ok(mut maximized) = self.world.get::<&mut Maximized>(entity) {
            maximized.centre = centre;
            maximized.rotation = rotation;
        }
        let Ok(mut end) = self.world.get::<&Transform>(entity).map(|t| AnimSnapshot::of(&t)) else {
            return;
        };
        end.translation = self.maximized_translation(entity).unwrap_or(centre);
        end.rotation = rotation;
        end.opacity = 1.0;
        self.pose_window(entity, end);
    }

    /// Tweens a mapped window; one that is not shown yet takes the pose at once, so its
    /// open animation ends there.
    fn pose_window(&mut self, entity: Entity, end: AnimSnapshot) {
        let shown = self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| s.visible);
        if shown {
            self.tween_to(entity, end);
            return;
        }
        let _ = self.world.remove_one::<Billboard>(entity);
        let _ = self.world.remove_one::<Tween>(entity);
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            end.apply_to(transform);
        }
        self.restore_billboard(entity);
    }

    fn maximized_translation(&self, entity: Entity) -> Option<Vector3<f32>> {
        let (centre, rotation) = self.world.get::<&Maximized>(entity).map(|m| (m.centre, m.rotation)).ok()?;
        let buffer = self.world.get::<&WaylandSurface>(entity).map(|s| s.size).ok()?;
        if buffer.0 == 0 || buffer.1 == 0 {
            return Some(centre);
        }
        let toplevel = self.toplevel_for(entity)?;
        let geometry = window_geometry(toplevel.wl_surface(), buffer);
        Some(geometry_centred(centre, rotation, buffer, geometry))
    }

    /// Runs on each commit of a window, after its quad took the new buffer size.
    pub fn centre_maximized_window(&mut self, surface_id: &ObjectId) {
        let Some(entity) = self
            .world
            .query::<(&WaylandSurface, &Maximized)>()
            .iter()
            .find(|(_, (s, _))| &s.id == surface_id)
            .map(|(entity, _)| entity)
        else {
            return;
        };
        if self.is_raised(entity) || self.is_minimized(entity) {
            return;
        }
        let Some(translation) = self.maximized_translation(entity) else {
            return;
        };
        if let Ok((transform, tween)) = self.world.query_one_mut::<(&mut Transform, Option<&mut Tween>)>(entity) {
            match tween {
                Some(tween) => tween.end.translation = translation,
                None => transform.translation = translation,
            }
        }
    }

    pub fn unmaximize_window(&mut self, entity: Entity) {
        let Some(toplevel) = self.toplevel_for(entity) else {
            return;
        };
        if self.is_raised(entity) {
            toplevel.send_configure();
            return;
        }
        let Ok(saved) = self.world.remove_one::<Maximized>(entity) else {
            toplevel.send_configure();
            return;
        };
        toplevel.with_pending_state(|state| {
            state.size = Some(saved.size.into());
            state.states.unset(xdg_toplevel::State::Maximized);
        });
        toplevel.send_configure();
        self.pose_window(entity, saved.pose);
        self.wgpu_state.camera_controller.set_pose(saved.camera);
    }

    /// A grabbed maximized window comes back to its own size where it is, turned back to its
    /// old angle; the camera stays. Returns restored ÷ maximized size, per axis.
    pub fn unmaximize_for_drag(&mut self, entity: Entity) -> Option<(f32, f32)> {
        if !self.is_maximized(entity) {
            return None;
        }
        let toplevel = self.toplevel_for(entity)?;
        let maximized = self.geometry_size(entity, &toplevel);
        let saved = self.world.remove_one::<Maximized>(entity).ok()?;
        toplevel.with_pending_state(|state| {
            state.size = Some(saved.size.into());
            state.states.unset(xdg_toplevel::State::Maximized);
        });
        toplevel.send_configure();
        let _ = self.world.remove_one::<Tween>(entity);
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            transform.rotation = saved.pose.rotation;
        }
        self.restore_billboard(entity);
        Some((
            saved.size.0 as f32 / maximized.0.max(1) as f32,
            saved.size.1 as f32 / maximized.1.max(1) as f32,
        ))
    }

    /// The output changed size: maximized windows follow it.
    pub fn refit_maximized_windows(&mut self) {
        // A minimized one is re-fitted when it is restored.
        let maximized: Vec<Entity> = self
            .world
            .query::<&Maximized>()
            .without::<&Minimized>()
            .iter()
            .map(|(entity, _)| entity)
            .collect();
        for entity in maximized {
            if let Some(toplevel) = self.toplevel_for(entity) {
                self.fit_maximized(entity, &toplevel);
            }
        }
    }
}

/// Windows as given, then the minimized ones in the order they went.
pub fn minimized_last<T: Copy>(windows: &[(T, Option<u64>)]) -> Vec<T> {
    let mut minimized: Vec<(T, u64)> =
        windows.iter().filter_map(|(w, order)| order.map(|o| (*w, o))).collect();
    minimized.sort_by_key(|(_, order)| *order);
    windows
        .iter()
        .filter(|(_, order)| order.is_none())
        .map(|(w, _)| *w)
        .chain(minimized.into_iter().map(|(w, _)| w))
        .collect()
}

/// Where a minimized window sinks to: `depth` further along the view.
pub fn sunk(translation: Vector3<f32>, view_forward: Vector3<f32>, depth: f32) -> Vector3<f32> {
    translation + view_forward * depth
}

impl SpatilState {
    pub fn is_minimized(&self, entity: Entity) -> bool {
        self.world.satisfies::<&Minimized>(entity).unwrap_or(false)
    }

    pub fn entity_for_window_id(&self, window_id: u32) -> Option<Entity> {
        self.world
            .query::<&WaylandSurface>()
            .iter()
            .find(|(_, s)| s.window_id == window_id && !s.closing && window_id != crate::scene::components::POPUP_WINDOW_ID)
            .map(|(entity, _)| entity)
    }

    /// Toplevels in switching order. Until A6 adds recency, mapped windows go by id.
    pub fn window_order(&self) -> Vec<Entity> {
        let mut windows: Vec<(Entity, u32, Option<u64>)> = self
            .world
            .query::<(&WaylandSurface, Option<&Minimized>)>()
            .without::<&crate::scene::components::Popup>()
            .without::<&crate::scene::components::Tethered>()
            .iter()
            .filter(|(_, (s, _))| !s.closing)
            .map(|(entity, (s, minimized))| (entity, s.window_id, minimized.map(|m| m.order)))
            .collect();
        windows.sort_by_key(|(_, id, _)| *id);
        let entries: Vec<(Entity, Option<u64>)> = windows.into_iter().map(|(e, _, o)| (e, o)).collect();
        minimized_last(&entries)
    }

    pub fn minimize_window(&mut self, entity: Entity) {
        let entity = self.family_root(entity);
        if self.is_minimized(entity) || self.toplevel_for(entity).is_none() {
            return;
        }
        let ambient = self.world.get::<&Presentation>(entity).ok().map(|p| p.ambient);
        if ambient.is_some() {
            self.return_to_ambient(entity);
        }
        if self.drag.as_ref().is_some_and(|d| d.entity == entity) {
            self.drag = None;
        }
        self.drop_resize_of(entity);
        let Ok(current) = self.world.get::<&Transform>(entity).map(|t| AnimSnapshot::of(&t)) else {
            return;
        };
        let pose = ambient.unwrap_or(current);
        let order = self
            .world
            .query::<&Minimized>()
            .iter()
            .map(|(_, m)| m.order + 1)
            .max()
            .unwrap_or(0);
        let depth = self.config.scene_graph.minimize_depth;
        let target = sunk(pose.translation, self.wgpu_state.camera.forward(), depth);
        let _ = self.world.insert_one(entity, Minimized { pose, order });
        self.spring_to(entity, target);

        if self.focused_entity() == Some(entity)
            && let Some(keyboard) = self.seat.get_keyboard()
        {
            let serial = smithay::utils::SERIAL_COUNTER.next_serial();
            keyboard.set_focus(self, None, serial);
        }
    }

    /// Springs a minimized window back and focuses it; false if it was not minimized.
    pub fn restore_window(&mut self, entity: Entity) -> bool {
        let entity = self.family_root(entity);
        if self.session_locked() {
            return false;
        }
        let Ok(saved) = self.world.remove_one::<Minimized>(entity) else {
            return false;
        };
        match self.toplevel_for(entity) {
            Some(toplevel) if self.is_maximized(entity) => self.fit_maximized(entity, &toplevel),
            _ => self.spring_to(entity, saved.pose.translation),
        }
        self.focus_entity(entity);
        true
    }

    fn spring_to(&mut self, entity: Entity, target: Vector3<f32>) {
        let _ = self.world.remove_one::<Tween>(entity);
        if !self.config.animation.enabled {
            let _ = self.world.remove_one::<Velocity>(entity);
            let _ = self.world.remove_one::<Spring>(entity);
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
                transform.translation = target;
            }
            return;
        }
        let spring = Spring {
            anchor: target,
            axis: None,
            stiffness: self.config.animation.spring_stiffness,
            damping: self.config.animation.spring_damping,
        };
        let _ = self.world.insert(entity, (Velocity::linear(Vector3::zero()), spring));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimized_windows_go_last_in_the_order_they_went() {
        let windows = [(1, None), (2, Some(7)), (3, None), (4, Some(3)), (5, None)];
        assert_eq!(minimized_last(&windows), vec![1, 3, 5, 4, 2]);
        assert_eq!(minimized_last::<u32>(&[]), Vec::<u32>::new());
    }

    #[test]
    fn a_minimized_window_sinks_along_the_view() {
        let forward = Vector3::new(0.0, -0.6, -0.8);
        let at = Vector3::new(0.5, 0.2, -0.5);
        let deep = sunk(at, forward, 6.0);
        assert!(((deep - at).magnitude() - 6.0).abs() < 1e-5);
        assert!((deep - at).normalize().dot(forward) > 0.9999);
    }
    use cgmath::{Deg, InnerSpace, One, Rotation3};
    use smithay::utils::Rectangle;

    use crate::scene::mode::fit_distance;

    #[test]
    fn the_maximized_distance_shows_one_buffer_pixel_per_screen_pixel() {
        let (fovy, screen_h) = (45.0f32, 1080.0f32);
        let distance = fit_distance(fovy, screen_h / WORLD_SCALE, 1.0);
        let view_height = 2.0 * distance * (fovy / 2.0).to_radians().tan();
        let pixel_on_screen = (1.0 / WORLD_SCALE) / view_height * screen_h;
        assert!((pixel_on_screen - 1.0).abs() < 1e-4, "{pixel_on_screen}");
    }

    #[test]
    fn a_shadowed_buffer_is_shifted_so_its_frame_is_centred() {
        let target = Vector3::new(0.0, 0.0, 1.0);
        let facing = Quaternion::one();
        // No shadow: the buffer centre is the geometry centre.
        let plain = Rectangle::new((0, 0).into(), (1920, 1080).into());
        assert!((geometry_centred(target, facing, (1920, 1080), plain) - target).magnitude() < 1e-6);

        // A shadow of 10 px left/top and 30 px right/bottom puts the frame 10 px up-left of
        // the buffer centre, so the buffer goes 10 px down-right.
        let shadowed = Rectangle::new((10, 10).into(), (1920, 1080).into());
        let centre = geometry_centred(target, facing, (1960, 1120), shadowed);
        let shift = (centre - target) * WORLD_SCALE;
        assert!((shift.x - 10.0).abs() < 1e-3 && (shift.y + 10.0).abs() < 1e-3, "{shift:?}");

        // Turned windows shift along their own axes.
        let turned = Quaternion::from_angle_y(Deg(30.0));
        let centre = geometry_centred(target, turned, (1960, 1120), shadowed);
        let local = turned.conjugate() * (centre - target) * WORLD_SCALE;
        assert!((local.x - 10.0).abs() < 1e-3 && (local.y + 10.0).abs() < 1e-3, "{local:?}");
    }
}
