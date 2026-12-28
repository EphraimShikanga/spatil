//! Each window's address, and the pose it gives the window.

use cgmath::Vector3;
use hecs::Entity;
use spatil_config::Workspaces;
use spatil_world::animation::Easing;
use spatil_world::body::{Family, Place, Pose, Travel};
use spatil_world::layout::Layout;
use spatil_world::layout::Site;
use spatil_world::placing::{Distances, WIDTH, together};
use spatil_world::village::{Address, Destination, Stand, Villages, apart};

use crate::scene::WORLD_SCALE;
use crate::scene::animation::{self, AnimSnapshot, OnComplete, Tween};
use crate::scene::components::{Maximized, Minimized, Spring, Transform, Velocity, WaylandSurface};
use crate::state::SpatilState;

const PIXEL: f32 = 1.0 / WORLD_SCALE;

fn distances(set: &Workspaces) -> Distances {
    let Workspaces { circle_size: circle, join, leave, pair, unpair, merge, split } = set.checked().0;
    Distances { join, leave, pair, unpair, circle, merge, split }
}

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

    /// Where a window of this size rests, in a village or on its own. None if it is in neither.
    fn home_of_size(&self, entity: Entity, size: [f32; 2]) -> Option<AnimSnapshot> {
        let layout = self.layout();
        let window = layout.window(&layout.home(&self.villages, entity)?, size, PIXEL);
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
            || self.holding(entity)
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

    /// Changes who is where. Whoever has another place after it is on the way there, but for `held`.
    pub(crate) fn rearrange<R>(&mut self, held: Option<Entity>, change: impl FnOnce(&mut Villages<Entity>) -> R) -> R {
        let layout = self.layout();
        let sites = |villages: &Villages<Entity>| -> Vec<(Entity, Option<Site>)> {
            villages.everyone().into_iter().map(|window| (window, layout.home(villages, window))).collect()
        };
        let before = sites(&self.villages);
        let result = change(&mut self.villages);
        let moved: Vec<Entity> =
            sites(&self.villages).into_iter().filter(|now| Some(now.0) != held && !self.is_modelled(now.0) && !before.contains(now)).map(|(window, _)| window).collect();
        for window in moved {
            self.go_home(window, self.config.animation.open_ms);
            self.refit_at_home(window);
        }
        result
    }

    /// A maximized window's place moved, and its monitor-filling size with it.
    pub(crate) fn refit_at_home(&mut self, entity: Entity) {
        if self.is_minimized(entity) || !self.is_maximized(entity) {
            return;
        }
        let from = self.place_before(entity);
        if let (Some(from), Ok(mut maximized)) = (from, self.world.get::<&mut Maximized>(entity)) {
            maximized.from = from;
        }
        if let Some(toplevel) = self.toplevel_for(entity) {
            self.fit_maximized(entity, &toplevel);
        }
    }

    /// Gives a window that place. It hasn't moved yet when this returns true, but any others that
    /// have to are on their way.
    pub(crate) fn settle_at(&mut self, entity: Entity, to: Destination<Entity>) -> bool {
        if !self.rearrange(Some(entity), |villages| villages.settle(entity, to)) {
            return false;
        }
        if self.focused_entity() == Some(entity)
            && let Some(address) = self.villages.address_of(entity)
        {
            self.villages.visit(address.village);
        }
        true
    }

    /// The address someone there is at or nearest to, `ahead` on the plane one unit ahead being
    /// the middle of what they see. None in the open, and at a window that stands alone.
    pub(crate) fn address_at(&self, place: &Place, ahead: [f32; 2]) -> Option<Address> {
        if let Some(entity) = place.window.and_then(|id| self.entity_for_window_id(id)).filter(|e| self.villages.has(*e)) {
            return self.villages.address_of(entity);
        }
        let layout = self.layout();
        let pose = Pose { pitch: 0.0, ..place.pose };
        let village = self.villages.standing_in(layout.on_land(pose.position))?;
        layout.nearest_in(&self.villages, village, pose.position + pose.through(ahead) * layout.distance, layout.floor_at(pose.position.y))
    }

    pub(crate) fn distances(&self) -> Distances {
        distances(&self.config.workspaces)
    }

    /// Where a new window goes for someone there: the next free place, beside the window they are
    /// at or would cover, or in front of them on its own.
    pub(crate) fn opening_at(&self, place: &Place, ahead: [f32; 2], floors: &[u8]) -> Destination<Entity> {
        if let Some(near) = self.address_at(place, ahead) {
            return Destination::Place(self.villages.next_free(near, floors));
        }
        let layout = self.layout();
        let pose = Pose { pitch: 0.0, ..place.pose };
        let at = layout.on_land(pose.position + pose.through(ahead) * layout.distance);
        let floor = floors.first().copied().unwrap_or(0);
        let here = place.window.and_then(|id| self.entity_for_window_id(id)).and_then(|e| Some((e, self.villages.stand_of(e)?)));
        let covered = || {
            let near = self.villages.alone().iter().map(|(window, stand)| (*window, *stand, apart(stand.at, at)));
            let nearest = near.filter(|(.., away)| *away <= self.distances().pair * WIDTH).min_by(|a, b| a.2.total_cmp(&b.2));
            nearest.map(|(window, stand, _)| (window, stand))
        };
        match here.or_else(covered) {
            Some((window, stand)) => together(window, &stand, stand.at, floor),
            None => Destination::Alone(Stand { at, heading: pose.heading, floor }),
        }
    }

    /// The village you are in, or on the way to.
    pub(crate) fn village_here(&self) -> Option<u32> {
        self.address_at(&self.wgpu_state.body.place(), self.pointer_ahead()).map(|address| address.village)
    }

    /// The nearest free place to there in the village around it; in the open, right there on its own.
    pub(crate) fn settle_near(&mut self, entity: Entity, point: Vector3<f32>) {
        let (layout, size) = (self.layout(), self.world_size(entity).unwrap_or([0.0; 2]));
        let to = match layout.nearest_free(&self.villages, point, size, Some(entity), None) {
            Some(address) => Destination::Place(address),
            None => self.alone_at(point),
        };
        self.settle_at(entity, to);
    }

    /// On its own there, turned the way you are.
    pub(crate) fn alone_at(&self, point: Vector3<f32>) -> Destination<Entity> {
        let layout = self.layout();
        let heading = self.wgpu_state.body.place().pose.heading;
        Destination::Alone(Stand { at: layout.on_land(point), heading, floor: layout.floor_at(point.y) })
    }

    /// The monitors or the kind of world changed: every address stays, and is somewhere new. You
    /// stay where you were among them.
    pub(crate) fn follow_layout(&mut self) {
        let layout = self.layout();
        let Some(old) = self.laid_out.replace(layout).filter(|old| *old != layout) else {
            return;
        };
        self.cancel_drag();
        let other_world = matches!(old.family, Family::Open) != matches!(layout.family, Family::Open);
        let ms = if other_world { self.config.animation.switch_ms } else { 0.0 };
        for entity in self.villages.everyone() {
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
        if let Some(before) = at.filter(|e| self.villages.has(*e)).and_then(|e| self.place_before(e)) {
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
                    "named": v.named,
                    "at": middle.map(|m| [m.x, m.z]),
                    "buildings": self.villages.buildings(v.number),
                })
            })
            .collect()
    }

    pub(crate) fn address_report(&self, entity: Entity) -> Option<Address> {
        self.villages.address_of(entity)
    }

    /// Whether it stands in no village.
    pub(crate) fn alone_report(&self, entity: Entity) -> bool {
        self.villages.stand_of(entity).is_some()
    }
}

#[cfg(test)]
#[path = "../tests/state/places.rs"]
mod tests;
