//! Maximize and minimize: window states that are neither presentation nor modal.

use cgmath::{InnerSpace, Quaternion, Vector3, Zero};
use hecs::Entity;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::wayland::shell::xdg::ToplevelSurface;

use smithay::utils::{Logical, Rectangle};

use crate::input::resize::{WindowPlane, window_geometry};
use crate::renderer::orb::Corner;
use crate::scene::WORLD_SCALE;
use crate::scene::animation::{self, AnimSnapshot, Tween};
use crate::scene::components::{
    Billboard, Maximized, Minimized, Presentation, Spring, Transform, Velocity, WaylandSurface,
    WindowState,
};
use crate::state::SpatilState;

/// How far behind the one in front each older maximized window waits, in world units: far
/// enough that it never shows through, near enough that it is hidden behind the front one.
const MAXIMIZED_STEP: f32 = 0.04;

/// What a maximized window may cover: the zone panels leave, less a band across the output
/// at the orb's height (its margin beyond it too), so no title bar sits under the orb.
pub fn maximize_area(
    zone: Rectangle<i32, Logical>,
    orb: Option<(Rectangle<i32, Logical>, Corner)>,
    margin: i32,
) -> Rectangle<i32, Logical> {
    let Some((orb, corner)) = orb else {
        return zone;
    };
    let (top, bottom) = (zone.loc.y, zone.loc.y + zone.size.h);
    let (top, bottom) = match corner {
        Corner::TopLeft | Corner::TopRight => ((orb.loc.y + orb.size.h + margin).max(top), bottom),
        Corner::BottomLeft | Corner::BottomRight => (top, (orb.loc.y - margin).min(bottom)),
    };
    if bottom - top < zone.size.h / 2 {
        return zone;
    }
    Rectangle::new((zone.loc.x, top).into(), (zone.size.w, bottom - top).into())
}

/// Screen pixels from the output's centre to the area's centre.
pub fn area_offset(area: Rectangle<i32, Logical>, screen: (f32, f32)) -> (f32, f32) {
    (
        area.loc.x as f32 + area.size.w as f32 / 2.0 - screen.0 / 2.0,
        area.loc.y as f32 + area.size.h as f32 / 2.0 - screen.1 / 2.0,
    )
}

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
            let Some(pose) = animation::resting_pose(&self.world, entity) else {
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
                    back: Vector3::zero(),
                },
            );
        }
        self.fit_maximized(entity, &toplevel);
        self.focus_entity(entity);
    }

    /// The area maximized windows fill now.
    pub fn maximize_area_now(&self) -> Rectangle<i32, Logical> {
        let margin = self.wgpu_state.orb.margin.round().max(0.0) as i32;
        maximize_area(self.orb_zone(), self.orb_home(), margin)
    }

    fn fit_maximized(&mut self, entity: Entity, toplevel: &ToplevelSurface) {
        let area = self.maximize_area_now();
        let (w, h) = (area.size.w.max(1), area.size.h.max(1));
        toplevel.with_pending_state(|state| {
            state.size = Some((w, h).into());
            state.states.set(xdg_toplevel::State::Maximized);
        });
        toplevel.send_configure();

        let mode = self.config.scene_graph.scene_mode();
        let screen = (self.wgpu_state.width.max(1) as f32, self.wgpu_state.height.max(1) as f32);
        // One buffer pixel per screen pixel: the view is exactly the screen's height deep;
        // at that depth a screen pixel is a buffer pixel, so the area's offset moves it there.
        let camera = self.wgpu_state.settled_camera(mode);
        let (right, up) = camera.screen_axes();
        let (dx, dy) = area_offset(area, screen);
        let centre = self.wgpu_state.fit_placement(mode, screen.1 / WORLD_SCALE, 1.0)
            + (right * dx - up * dy) / WORLD_SCALE;
        let rotation = self.wgpu_state.facing_rotation(mode);
        if let Ok(mut maximized) = self.world.get::<&mut Maximized>(entity) {
            maximized.centre = centre;
            maximized.rotation = rotation;
            maximized.back = camera.forward().normalize();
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
        let (centre, rotation, back) =
            self.world.get::<&Maximized>(entity).map(|m| (m.centre, m.rotation, m.back)).ok()?;
        let behind = back * MAXIMIZED_STEP * self.maximized_stack.iter().position(|e| *e == entity).unwrap_or(0) as f32;
        let buffer = self.world.get::<&WaylandSurface>(entity).map(|s| s.size).ok()?;
        if buffer.0 == 0 || buffer.1 == 0 {
            return Some(centre + behind);
        }
        let toplevel = self.toplevel_for(entity)?;
        let geometry = window_geometry(toplevel.wl_surface(), buffer);
        Some(geometry_centred(centre, rotation, buffer, geometry) + behind)
    }

    /// Maximized windows in the world (not raised, not minimized), most recent first.
    fn maximized_in_order(&self) -> Vec<Entity> {
        self.window_order()
            .into_iter()
            .filter(|e| self.is_maximized(*e) && !self.is_raised(*e) && !self.is_minimized(*e))
            .collect()
    }

    /// Once a frame: maximized windows follow the area they fill (a panel, the orb's corner,
    /// the output), and when the most recent one changes the stack steps to its new places.
    pub fn tick_maximized(&mut self) {
        let area = self.maximize_area_now();
        if self.maximized_area.is_some_and(|fitted| fitted != area) {
            self.refit_maximized_windows();
        }
        self.maximized_area = Some(area);

        let order = self.maximized_in_order();
        if order == self.maximized_stack {
            return;
        }
        self.maximized_stack = order.clone();
        for entity in order {
            let Some(target) = self.maximized_translation(entity) else {
                continue;
            };
            let still = match self.world.query_one_mut::<(&Transform, Option<&mut Tween>)>(entity) {
                Ok((_, Some(tween))) => {
                    tween.end.translation = target;
                    continue;
                }
                Ok((transform, None)) if (transform.translation - target).magnitude2() > 1e-8 => {
                    let mut end = AnimSnapshot::of(transform);
                    end.translation = target;
                    end
                }
                _ => continue,
            };
            self.tween_to(entity, still);
        }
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
        let Some(current) = animation::resting_pose(&self.world, entity) else {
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

    pub(crate) fn spring_to(&mut self, entity: Entity, target: Vector3<f32>) {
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

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_maximized_window_leaves_the_orbs_band_free() {
        let zone = rect(0, 0, 1920, 1080);
        // A 56 px orb 26 px in from the top right: the band ends 26 px below it.
        let top = maximize_area(zone, Some((rect(1838, 26, 56, 56), Corner::TopRight)), 26);
        assert_eq!(top, rect(0, 108, 1920, 972));
        let bottom = maximize_area(zone, Some((rect(26, 998, 56, 56), Corner::BottomLeft)), 26);
        assert_eq!(bottom, rect(0, 0, 1920, 972));
        assert_eq!(maximize_area(zone, None, 26), zone, "no orb, the whole zone");
    }

    #[test]
    fn a_panel_zone_comes_first_and_a_huge_orb_is_ignored() {
        let panel = rect(0, 40, 1920, 1040);
        let area = maximize_area(panel, Some((rect(1838, 66, 56, 56), Corner::TopRight)), 26);
        assert_eq!(area, rect(0, 148, 1920, 932));
        let tiny = rect(0, 0, 400, 200);
        assert_eq!(maximize_area(tiny, Some((rect(318, 26, 56, 120), Corner::TopRight)), 26), tiny);
    }

    #[test]
    fn the_area_offset_is_from_the_screen_centre() {
        assert_eq!(area_offset(rect(0, 108, 1920, 972), (1920.0, 1080.0)), (0.0, 54.0));
        assert_eq!(area_offset(rect(0, 0, 1920, 1080), (1920.0, 1080.0)), (0.0, 0.0));
    }
}
