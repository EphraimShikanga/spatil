//! What an output's removal leaves behind: windows only it showed, surfaces it fed, layers bound to it.

use cgmath::Matrix4;
use hecs::Entity;
use smithay::desktop::PopupManager;
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::outputs::{OpenedOn, focus_at_depth, pull_into_view, quad_in_view, quad_wholly_in_view};
use crate::scene::systems::local_matrix;
use crate::scene::animation::{self, AnimSnapshot, Easing, OnComplete};
use crate::scene::components::{Presentation, Transform, WaylandSurface, WindowState};
use crate::state::SpatilState;
use crate::state::frame_callbacks::forget_output_on;

fn pose_matrix(pose: &AnimSnapshot) -> Matrix4<f32> {
    Matrix4::from_translation(pose.translation)
        * Matrix4::from(pose.rotation)
        * Matrix4::from_nonuniform_scale(pose.scale.x, pose.scale.y, pose.scale.z)
}

impl SpatilState {
    /// Presented and Fullscreen windows are sized to the primary: when it goes they go back to
    /// Ambient. Their poses.
    pub(crate) fn return_presented_from(&mut self, output: &Output) -> Vec<(Entity, AnimSnapshot)> {
        let mut returned = Vec::new();
        if self.primary_output().as_ref() != Some(output) {
            return returned;
        }
        for toplevel in self.toplevels.clone() {
            let surface = toplevel.wl_surface();
            let Some(entity) = self.entity_for_surface(&surface.id()) else { continue };
            let Ok(presentation) = self.world.get::<&Presentation>(entity).map(|p| (p.state, p.ambient)) else { continue };
            let (state, ambient) = presentation;
            if matches!(state, WindowState::Presented | WindowState::Fullscreen) {
                self.return_to_ambient(entity);
                returned.push((entity, ambient));
            }
        }
        returned
    }

    /// No surface keeps `output` as the one it is shown on most, or it would hear nothing.
    pub(crate) fn forget_output(&self, output: &Output) {
        let mut surfaces: Vec<WlSurface> = Vec::new();
        for toplevel in &self.toplevels {
            let root = toplevel.wl_surface();
            surfaces.push(root.clone());
            surfaces.extend(PopupManager::popups_for_surface(root).map(|(p, _)| p.wl_surface().clone()));
        }
        surfaces.extend(self.layer_surfaces());
        surfaces.extend(self.outputs.iter().filter_map(|s| s.lock.surface.as_ref().map(|l| l.wl_surface().clone())));
        surfaces.extend(self.client_cursor_surface());
        surfaces.extend(self.ime_popup_surface());
        for surface in &surfaces {
            forget_output_on(surface, output);
        }
    }

    /// Layer surfaces whose client named `name`: the protocol says they close with it.
    pub(crate) fn close_bound_layers(&mut self, name: &str) {
        let bound: Vec<_> = self.outputs.bound_layers.iter().filter(|(_, n)| n.as_str() == name).map(|(id, _)| id.clone()).collect();
        if bound.is_empty() {
            return;
        }
        for layer in self.layer_shell_state.layer_surfaces() {
            if bound.contains(&layer.wl_surface().id()) {
                tracing::info!("closing a layer surface bound to {name}");
                layer.send_close();
            }
        }
        self.outputs.bound_layers.retain(|_, n| n.as_str() != name);
    }

    /// A window opened at the pointer, now that its size is known, is pulled in until it is
    /// wholly on the output it opened on.
    pub(crate) fn land_opened(&mut self, entity: Entity) {
        let Ok(opened) = self.world.remove_one::<OpenedOn>(entity) else { return };
        let Some(camera) = self.outputs.by_name(&opened.0).map(|s| s.camera) else { return };
        let Ok(mut transform) = self.world.get::<&mut Transform>(entity) else { return };
        let model = local_matrix(&transform);
        let view = camera.build_view_projection_matrix();
        let from = transform.translation;
        if quad_wholly_in_view(model, view) {
            return;
        }
        let to = focus_at_depth(&camera, from);
        transform.translation = pull_into_view(from, to, view, |p| Matrix4::from_translation(p - from) * model);
    }

    /// Windows the removed output's camera (`seen_by`) saw and no remaining one sees glide into
    /// the primary's view. `returned` are the windows just sent back to Ambient, with the poses
    /// they are headed to.
    pub(crate) fn rescue_stranded(&mut self, seen_by: Matrix4<f32>, returned: &[(Entity, AnimSnapshot)]) {
        let Some(primary) = self.outputs.primary() else { return };
        let camera = primary.camera;
        let primary_view = camera.build_view_projection_matrix();
        let views: Vec<Matrix4<f32>> = self.outputs.iter().map(|s| s.camera.build_view_projection_matrix()).collect();
        let mut roots: Vec<Entity> = Vec::new();
        for toplevel in &self.toplevels {
            let Some(entity) = self.entity_for_surface(&toplevel.wl_surface().id()) else { continue };
            let root = self.family_root(entity);
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        let switch_ms = self.config.animation.switch_ms;
        for entity in roots {
            if self.is_minimized(entity) || !self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| s.visible) {
                continue;
            }
            let heading = returned.iter().find(|(e, _)| *e == entity).map(|(_, pose)| *pose);
            if heading.is_none() && self.world.get::<&Presentation>(entity).is_ok() {
                continue;
            }
            let Some(rest) = heading.or_else(|| self.world.get::<&Transform>(entity).ok().map(|t| AnimSnapshot::of(&t))) else {
                continue;
            };
            let model = pose_matrix(&rest);
            if !quad_in_view(model, seen_by) || views.iter().any(|&vp| quad_in_view(model, vp)) {
                continue;
            }
            let from = rest.translation;
            let to = focus_at_depth(&camera, from);
            let at = pull_into_view(from, to, primary_view, |p| Matrix4::from_translation(p - from) * model);
            let end = AnimSnapshot { translation: at, ..rest };
            tracing::info!("a window only the removed output showed comes back into view");
            match self.world.get::<&Transform>(entity).map(|t| AnimSnapshot::of(&t)) {
                Ok(start) if self.config.animation.enabled => {
                    animation::tween_entity(&mut self.world, entity, start, end, switch_ms, Easing::EaseOutExpo, OnComplete::Remove);
                }
                _ => {
                    if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
                        end.apply_to(transform);
                    }
                }
            }
        }
    }
}
