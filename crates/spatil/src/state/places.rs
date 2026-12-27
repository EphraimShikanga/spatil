//! Each window's address, and the pose it gives the window.

use cgmath::Vector3;
use hecs::Entity;
use spatil_world::animation::Easing;
use spatil_world::body::{Family, Place, Pose, Travel};
use spatil_world::layout::Layout;
use spatil_world::village::{Address, Destination};

use crate::scene::WORLD_SCALE;
use crate::scene::animation::{self, AnimSnapshot, OnComplete, Tween};
use crate::scene::components::{Maximized, Minimized, Spring, Transform, Velocity, WaylandSurface};
use crate::state::SpatilState;

const PIXEL: f32 = 1.0 / WORLD_SCALE;

impl SpatilState {
    pub(crate) fn layout(&self) -> Layout {
        let (w, h) = self.primary_size();
        let main = [w as f32 * PIXEL, h as f32 * PIXEL];
        let storey = self.outputs.iter().map(|s| s.size().1 as f32 * PIXEL).fold(main[1], f32::max);
        let family = match self.wgpu_state.family() {
            Family::Ground { floor, .. } => Family::ground(floor, main[1]),
            Family::Open => Family::Open,
        };
        Layout { main, storey, distance: self.wgpu_state.reading_distance(main[1]), family }
    }

    fn world_size(&self, entity: Entity) -> Option<[f32; 2]> {
        let (w, h) = self.world.get::<&WaylandSurface>(entity).ok()?.size;
        Some([w as f32 * PIXEL, h as f32 * PIXEL])
    }

    /// Where a window of this size rests at its address. None without one.
    fn home_of_size(&self, entity: Entity, size: [f32; 2]) -> Option<AnimSnapshot> {
        let address = self.villages.address_of(entity)?;
        let layout = self.layout();
        let window = layout.window(&layout.site(&self.villages.square_of(address)?, address), size, PIXEL);
        Some(AnimSnapshot {
            translation: window.centre,
            rotation: window.rotation,
            scale: Vector3::new(window.size[0], window.size[1], 1.0),
            opacity: 1.0,
        })
    }

    pub(crate) fn home(&self, entity: Entity) -> Option<AnimSnapshot> {
        self.home_of_size(entity, self.world_size(entity)?)
    }

    /// Where a window that left its place at `saved` goes back to.
    pub(crate) fn back_from(&self, entity: Entity, saved: AnimSnapshot) -> AnimSnapshot {
        self.home_of_size(entity, [saved.scale.x, saved.scale.y]).unwrap_or(saved)
    }

    /// Off its place for now: raised, maximized, minimized or in your hands.
    fn away(&self, entity: Entity) -> bool {
        self.is_raised(entity)
            || self.is_maximized(entity)
            || self.is_minimized(entity)
            || self.drag.as_ref().is_some_and(|d| d.entity == entity)
            || self.resize.as_ref().is_some_and(|r| r.entity == entity)
    }

    /// A window's size in the world for a buffer of `size`: one unit a thousand pixels, less where
    /// its place is smaller than it is.
    pub(crate) fn drawn_size(&self, entity: Entity, size: (u32, u32)) -> Vector3<f32> {
        let natural = [size.0 as f32 * PIXEL, size.1 as f32 * PIXEL];
        if let Some(resize) = self.resize.as_ref().filter(|r| r.entity == entity) {
            let (x, y) = resize.units_per_px();
            return Vector3::new(size.0 as f32 * x, size.1 as f32 * y, 1.0);
        }
        let home = match self.is_raised(entity) || self.is_maximized(entity) {
            true => None,
            false => self.home_of_size(entity, natural),
        };
        home.map_or(Vector3::new(natural[0], natural[1], 1.0), |home| home.scale)
    }

    /// Its size changed: it still stands in the middle of its place.
    pub(crate) fn keep_at_home(&mut self, entity: Entity) {
        if self.away(entity) {
            return;
        }
        let Some(home) = self.home(entity) else { return };
        if let Ok((transform, tween, spring)) =
            self.world.query_one_mut::<(&mut Transform, Option<&mut Tween>, Option<&mut Spring>)>(entity)
        {
            match (tween, spring) {
                (Some(tween), _) => (tween.end.translation, tween.end.rotation) = (home.translation, home.rotation),
                (None, Some(spring)) => spring.anchor = home.translation,
                (None, None) => (transform.translation, transform.rotation) = (home.translation, home.rotation),
            }
        }
    }

    /// Sends a window to its place, over `ms` if it is shown.
    pub(crate) fn go_home(&mut self, entity: Entity, ms: f32) {
        if self.is_minimized(entity) {
            let Some(home) = self.home(entity) else { return };
            let depth = self.config.scene_graph.minimize_depth;
            let sunk = crate::state::window_state::sunk(home.translation, self.wgpu_state.eye.forward(), depth);
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
                transform.rotation = home.rotation;
            }
            if let Ok(mut minimized) = self.world.get::<&mut Minimized>(entity) {
                minimized.pose = home;
            }
            return self.spring_to(entity, sunk);
        }
        if self.away(entity) {
            return;
        }
        let (Some(home), Ok(start)) = (self.home(entity), self.world.get::<&Transform>(entity).map(|t| AnimSnapshot::of(&t)))
        else {
            return;
        };
        let shown = self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| s.visible);
        if shown && ms > 0.0 && self.config.animation.enabled {
            return animation::tween_entity(&mut self.world, entity, start, home, ms, Easing::EaseOutExpo, OnComplete::Remove);
        }
        let _ = self.world.remove_one::<Tween>(entity);
        let _ = self.world.remove_one::<Velocity>(entity);
        let _ = self.world.remove_one::<Spring>(entity);
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            home.apply_to(transform);
        }
    }

    /// Gives a window that place, and any window it swaps with the one it leaves. Neither has
    /// moved yet when this returns true, but the other is on its way.
    pub(crate) fn settle_at(&mut self, entity: Entity, to: Destination) -> bool {
        let other = match to {
            Destination::Place(address) => self.villages.at(address).filter(|other| *other != entity),
            Destination::Land { .. } => None,
        };
        let Some(address) = self.villages.settle(entity, to) else {
            return false;
        };
        if self.focused_entity() == Some(entity) {
            self.villages.visit(address.village);
        }
        if let Some(other) = other {
            self.go_home(other, self.config.animation.open_ms);
        }
        true
    }

    /// Where someone there is: the address they are at or nearest to, or the land for a new
    /// village with its first window in front of them, `ahead` on the plane one unit ahead.
    pub(crate) fn whereabouts(&self, place: &Place, ahead: [f32; 2]) -> Destination {
        let at = place.window.and_then(|id| self.entity_for_window_id(id));
        if let Some(address) = at.and_then(|entity| self.villages.address_of(entity)) {
            return Destination::Place(address);
        }
        let layout = self.layout();
        let pose = Pose { pitch: 0.0, ..place.pose };
        let floor = layout.floor_at(pose.position.y);
        let point = pose.position + pose.through(ahead) * layout.distance;
        let village = self.villages.standing_in(layout.on_land(pose.position));
        match village.and_then(|number| layout.nearest_in(&self.villages, number, point, floor)) {
            Some(address) => Destination::Place(address),
            None => Destination::Land { square: layout.square_facing(point, pose.heading), floor, number: None },
        }
    }

    /// The village you are in, or on the way to.
    pub(crate) fn village_here(&self) -> Option<u32> {
        match self.whereabouts(&self.wgpu_state.body.place(), self.pointer_ahead()) {
            Destination::Place(address) => Some(address.village),
            Destination::Land { .. } => None,
        }
    }

    /// The nearest free place to where a window is, or a village of its own.
    pub(crate) fn settle_near(&mut self, entity: Entity, point: Vector3<f32>) {
        let (layout, size) = (self.layout(), self.world_size(entity).unwrap_or([0.0; 2]));
        let heading = self.wgpu_state.body.place().pose.heading;
        let to = match layout.nearest_free(&self.villages, point, size, Some(entity), None) {
            Some(address) => Destination::Place(address),
            None => Destination::Land { square: layout.square_facing(point, heading), floor: layout.floor_at(point.y), number: None },
        };
        self.settle_at(entity, to);
    }

    /// The monitors or the kind of world changed: every address stays, and is somewhere new. You
    /// stay where you were among them.
    pub(crate) fn follow_layout(&mut self) {
        let layout = self.layout();
        let Some(old) = self.laid_out.replace(layout).filter(|old| *old != layout) else {
            return;
        };
        let other_world = matches!(old.family, Family::Open) != matches!(layout.family, Family::Open);
        let ms = if other_world { self.config.animation.switch_ms } else { 0.0 };
        for (entity, _) in self.villages.windows().to_vec() {
            self.go_home(entity, ms);
        }
        let maximized: Vec<Entity> = self.world.query::<&Maximized>().iter().map(|(entity, _)| entity).collect();
        for entity in maximized {
            let from = self.home(entity).and_then(|_| self.place_before(entity));
            if let (Some(from), Ok(mut maximized)) = (from, self.world.get::<&mut Maximized>(entity)) {
                maximized.from = from;
            }
        }
        self.refit_maximized_windows();

        let family = self.wgpu_state.family();
        let live = self.stand_again(self.wgpu_state.body.place(), &old, &layout);
        let body = &mut self.wgpu_state.body;
        match other_world && self.config.animation.enabled {
            true => body.go(live, Travel::Fly),
            false => body.stand_at(live),
        }
        if live.window.is_none() {
            body.start_settling(family);
        }
        if self.independent() {
            let active = self.outputs.active.clone();
            let others: Vec<(String, Place)> =
                self.outputs.iter().filter(|s| s.name() != active).map(|s| (s.name().to_string(), s.view.place())).collect();
            for (name, place) in others {
                let place = self.stand_again(place, &old, &layout);
                if let Some(slot) = self.outputs.by_name_mut(&name) {
                    slot.view.stand_at(place);
                }
            }
        }
        if !other_world {
            self.repose_raised();
        }
    }

    fn stand_again(&self, place: Place, old: &Layout, new: &Layout) -> Place {
        let at = place.window.and_then(|id| self.entity_for_window_id(id));
        if let Some(before) = at.filter(|e| self.villages.address_of(*e).is_some()).and_then(|e| self.place_before(e)) {
            return before;
        }
        let [x, z] = old.on_land(place.pose.position);
        let up = (place.pose.position.y - old.foot(0)) / old.storey;
        let position = Vector3::new(x * new.radius(), new.foot(0) + up * new.storey, z * new.radius());
        Place { pose: Pose { position, ..place.pose }, window: place.window }
    }

    /// Villages and their buildings, for scripts.
    pub(crate) fn villages_report(&self) -> serde_json::Value {
        let layout = self.layout();
        self.villages
            .villages()
            .iter()
            .map(|v| {
                let middle = v.squares.first().map(|s| layout.middle(s));
                serde_json::json!({
                    "number": v.number,
                    "name": v.name(),
                    "named": v.name.is_some(),
                    "at": middle.map(|m| [m.x, m.z]),
                    "buildings": self.villages.buildings(v.number),
                })
            })
            .collect()
    }

    pub(crate) fn address_report(&self, entity: Entity) -> Option<Address> {
        self.villages.address_of(entity)
    }
}
