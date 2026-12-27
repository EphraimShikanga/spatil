//! Which windows a click reaches: one you can read takes it, the rest are somewhere to go.

use hecs::Entity;
use smithay::utils::{Logical, Point};
use spatil_world::body::State;
use spatil_world::landing::Window;

use crate::input::raycast::surface_size;
use crate::scene::components::{Popup, Transform, WaylandSurface};
use crate::state::SpatilState;

/// Any more see-through than this and clicks pass through.
const SOLID: f32 = 0.999;

impl SpatilState {
    /// The window `entity` belongs to, where it is drawn now. None for a raised one, which is
    /// always in front of you.
    fn window_seen(&self, entity: Entity) -> Option<Window> {
        let window = self.window_entity(entity);
        if self.is_raised(self.family_root(window)) {
            return None;
        }
        let surface = self.world.get::<&WaylandSurface>(window).ok()?;
        let width = surface_size(self, &surface)?.0;
        let model = self.world.get::<&Transform>(window).ok()?.world_matrix;
        Some(Window::drawn(&model, width))
    }

    pub(crate) fn shows_its_back(&self, entity: Entity, at: Point<f64, Logical>) -> bool {
        let (Some(window), Some(slot)) = (self.window_seen(entity), self.outputs.at(at)) else {
            return false;
        };
        window.seen_from_behind(cgmath::EuclideanSpace::to_vec(slot.camera.eye))
    }

    /// Whether a ray from your eye stops at it: not while you see through it, and a menu shows
    /// from the front only.
    pub(crate) fn in_the_way(&self, entity: Entity, at: Point<f64, Logical>) -> bool {
        let (Some(window), Some(slot)) = (self.window_seen(entity), self.outputs.at(at)) else {
            return true;
        };
        let eye = cgmath::EuclideanSpace::to_vec(slot.camera.eye);
        let menu = self.world.get::<&Popup>(entity).is_ok_and(|p| p.is_menu());
        window.solidity(eye, &slot.screen()) >= SOLID && !(menu && window.seen_from_behind(eye))
    }

    /// Whether a click at `at`, on `entity`, takes you to it instead of reaching the app. A menu
    /// or a drag in progress, or a game holding the pointer, always gets its clicks.
    pub(crate) fn is_somewhere_to_go(&self, entity: Entity, at: Point<f64, Logical>) -> bool {
        if self.pointer_constraint.is_some() || self.seat.get_pointer().is_some_and(|p| p.is_grabbed()) {
            return false;
        }
        let (Some(window), Some(slot)) = (self.window_seen(entity), self.outputs.at(at)) else {
            return false;
        };
        let body = self.body_of(slot.name());
        body.state() == State::Landing || !window.readable(body.pose(), &slot.screen())
    }
}
