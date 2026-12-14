//! Maximize and minimize: window states that are neither presentation nor modal.

use cgmath::{Quaternion, Vector3};
use hecs::Entity;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::input::resize::{WindowPlane, window_geometry};
use crate::scene::WORLD_SCALE;
use crate::scene::animation::{AnimSnapshot, Tween};
use crate::scene::components::{
    Billboard, Maximized, Presentation, Transform, WaylandSurface, WindowState,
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
        if self.is_raised(entity) {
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
        let maximized: Vec<Entity> = self
            .world
            .query::<&Maximized>()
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

#[cfg(test)]
mod tests {
    use super::*;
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
