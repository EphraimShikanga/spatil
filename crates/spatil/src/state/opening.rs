//! A new window on the glass: it grows over what was there, which goes back unseen.

use cgmath::{InnerSpace, Matrix3};
use hecs::Entity;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::{SurfaceAttributes, with_states};
use spatil_world::animation::Easing;
use spatil_world::body::{Pose, Travel};
use spatil_world::growth::{Drawn, Growth};

use crate::input::resize::window_geometry;
use crate::scene::animation::{AnimSnapshot, OnComplete, Tween, tween_entity};
use crate::scene::components::{Leaving, OnGlass, Opening, Presentation, Spring, Transform, Velocity, WaylandSurface};
use crate::state::SpatilState;
use crate::state::glass::NEARLY;

/// How long what a new window doesn't hide takes to fade away under it.
const FADES_MS: f32 = 100.0;
/// How long a window takes to appear in its place again.
const APPEARS_MS: f32 = 160.0;
/// Round corners and shadows aren't part of what has to be solid.
const CORNER: i32 = 24;

impl From<AnimSnapshot> for Drawn {
    fn from(at: AnimSnapshot) -> Self {
        Self { centre: at.translation, rotation: at.rotation, size: [at.scale.x, at.scale.y], opacity: at.opacity }
    }
}

impl From<Drawn> for AnimSnapshot {
    fn from(at: Drawn) -> Self {
        let scale = cgmath::Vector3::new(at.size[0], at.size[1], 1.0);
        Self { translation: at.centre, rotation: at.rotation, scale, opacity: at.opacity }
    }
}

impl SpatilState {
    /// A new window comes up to you, over what is on the glass or out of its place.
    pub(crate) fn open_up(&mut self, entity: Entity) {
        self.sync_active_view();
        let on = self.coming_to(entity);
        let Some(output) = self.outputs.get(on).map(|s| s.name().to_string()) else { return self.go_to_window(entity) };
        let covered = self.hold_for(entity, &output);
        // The world only shows round the windows' edges, where it had better not rush past.
        let travel = if covered && self.only_view_of(&output) { Travel::Fade } else { self.travel() };
        self.go_to_window_by(entity, travel);
        self.grow(entity, &output, covered);
        if covered {
            self.hint_the_way_out(&output);
        }
    }

    /// Whether nobody at another output would see you travel.
    fn only_view_of(&self, output: &str) -> bool {
        self.independent() || self.outputs.iter().all(|slot| slot.name() == output || !slot.power.on)
    }

    /// What is on `output`'s glass stays there, under `entity`, until that hides it. False if
    /// there is nothing.
    pub(crate) fn hold_for(&mut self, entity: Entity, output: &str) -> bool {
        let mut there = self.glasses.shown(output);
        there.extend(self.fullscreen_on(output).filter(|raised| !there.contains(raised)));
        there.retain(|window| *window != entity);
        if there.is_empty() || !self.config.animation.enabled || self.session_locked() {
            return !there.is_empty();
        }
        for (_, leaving) in self.world.query_mut::<&mut Leaving>().into_iter().filter(|(_, l)| l.output == output) {
            (leaving.under, leaving.depth) = (entity, leaving.depth + 1);
        }
        let from = *self.body_of(output).pose();
        for window in there {
            let Some(drawn) = self.world.get::<&Transform>(window).ok().map(|t| AnimSnapshot::of(&t).into()) else { continue };
            let _ = self.world.remove::<(Tween, Opening)>(window);
            let _ = self.world.remove::<(Velocity, Spring)>(window);
            let solid = self.is_fullscreen(window);
            let leaving = Leaving { output: output.to_string(), drawn, from, under: entity, depth: 1, solid, left: 1.0 };
            let _ = self.world.insert_one(window, leaving);
        }
        true
    }

    /// Starts a window that has just come to `output`'s glass on its way there.
    pub(crate) fn grow(&mut self, entity: Entity, output: &str, covered: bool) {
        if !self.config.animation.enabled || self.session_locked() || !self.is_raised(entity) {
            return;
        }
        let animation = &self.config.animation;
        let (open, travel) = (animation.open_ms / 1000.0, animation.travel_ms / 1000.0);
        let body = self.body_of(output);
        let (pose, goes) = (*body.pose(), body.moving());
        let (home, end) = (self.home(entity), self.raised_pose(entity, &pose));
        let growth = match (home, end) {
            _ if self.config.reduced_motion() => Growth::in_place(open),
            (Some(home), _) if !covered => Growth::out_of(home.into(), if goes { travel } else { open }),
            (Some(home), Some(end)) => {
                let axes: Matrix3<f32> = pose.axes();
                let towards = home.translation - end.translation;
                Growth::over([towards.dot(axes.x), towards.dot(axes.y)], open)
            }
            _ => Growth::over([0.0; 2], open),
        };
        let _ = self.world.remove::<(Velocity, Spring)>(entity);
        let _ = self.world.remove_one::<Tween>(entity);
        let _ = self.world.insert_one(entity, Opening(growth));
        self.put_raised(entity, &pose);
    }

    /// Still on its way to its tile.
    pub(crate) fn is_opening(&self, entity: Entity) -> bool {
        self.world.get::<&Opening>(entity).is_ok_and(|opening| opening.0.grows())
    }

    pub(crate) fn is_leaving(&self, entity: Entity) -> bool {
        self.world.satisfies::<&Leaving>(entity).unwrap_or(false)
    }

    /// Whether nothing under `entity` could be seen through it or beside it in its tile.
    fn hides_its_tile(&self, entity: Entity) -> bool {
        let Ok(size) = self.world.get::<&WaylandSurface>(entity).map(|s| s.size) else { return false };
        let Some(toplevel) = self.toplevel_for(entity) else { return false };
        let frame = window_geometry(toplevel.wl_surface(), size);
        let fills = match self.world.get::<&OnGlass>(entity) {
            _ if self.is_fullscreen(entity) => true,
            Ok(on) => frame.size.w + NEARLY >= on.tile.w && frame.size.h + NEARLY >= on.tile.h,
            Err(_) => false,
        };
        fills && (self.is_fullscreen(entity) || self.wgpu_state.windows_are_solid()) && self.is_solid(entity, frame)
    }

    /// Whether the app draws every pixel of `frame`.
    fn is_solid(&self, entity: Entity, frame: Rectangle<i32, Logical>) -> bool {
        /// Points looked at each way.
        const POINTS: i32 = 6;
        let Some(surface) = self.world.get::<&WaylandSurface>(entity).ok().map(|s| s.surface.clone()) else { return false };
        if !self.wgpu_state.has_alpha(&smithay::reexports::wayland_server::Resource::id(&surface)) {
            return true;
        }
        let at = |from: i32, length: i32, i: i32| from + CORNER + (length - 2 * CORNER).max(0) * i / (POINTS - 1);
        with_states(&surface, |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            let Some(solid) = &attributes.current().opaque_region else { return false };
            (0..POINTS * POINTS).all(|i| solid.contains((at(frame.loc.x, frame.size.w, i % POINTS), at(frame.loc.y, frame.size.h, i / POINTS))))
        })
    }

    pub(crate) fn tick_opening(&mut self, dt_ms: f32) {
        let mut done: Vec<Entity> = Vec::new();
        for (window, (opening, surface, on, raised)) in
            self.world.query_mut::<(&mut Opening, &WaylandSurface, Option<&OnGlass>, Option<&Presentation>)>()
        {
            opening.0.tick(dt_ms / 1000.0);
            if surface.closing || on.is_none() && raised.is_none() || opening.0.over_and_done() {
                done.push(window);
            }
        }
        for window in done {
            let _ = self.world.remove_one::<Opening>(window);
        }
        self.tick_leaving(dt_ms);
    }

    fn tick_leaving(&mut self, dt_ms: f32) {
        let leaving: Vec<(Entity, Entity, String)> =
            self.world.query::<&Leaving>().iter().map(|(window, l)| (window, l.under, l.output.clone())).collect();
        let mut back: Vec<Entity> = Vec::new();
        for (window, under, output) in leaving {
            if !self.world.get::<&WaylandSurface>(under).is_ok_and(|s| !s.closing) {
                back.push(window);
            } else if !self.is_raised(under) || self.session_locked() || self.outputs.by_name(&output).is_none() {
                self.send_home(window);
            } else if !(self.is_opening(under) && self.hides_its_tile(under)) {
                let gone = self.world.get::<&mut Leaving>(window).map_or(true, |mut l| {
                    l.left -= dt_ms / FADES_MS;
                    l.left <= 0.0 || l.drawn.opacity <= 0.0
                });
                if gone {
                    self.appear_at_home(window);
                }
            }
        }
        // The new one closed on the way: what it was about to replace is still what you're doing.
        if let Some(last) = self.last_used(&back) {
            self.take_up(last);
        }
        for window in back {
            self.send_home(window);
        }
    }

    /// A window held under another goes to its place, as it does from the glass.
    fn send_home(&mut self, window: Entity) {
        if self.world.remove_one::<Leaving>(window).is_ok() {
            self.go_home(window, self.config.animation.open_ms);
        }
    }

    /// It is in its place, where it only has to show again.
    pub(crate) fn appear_at_home(&mut self, window: Entity) {
        let _ = self.world.remove_one::<Leaving>(window);
        self.go_home(window, 0.0);
        if !self.config.animation.enabled || self.is_raised(window) {
            return;
        }
        let Ok(home) = self.world.get::<&Transform>(window).map(|t| AnimSnapshot::of(&t)) else { return };
        let start = AnimSnapshot { opacity: 0.0, ..home };
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(window) {
            start.apply_to(transform);
        }
        tween_entity(&mut self.world, window, start, home, APPEARS_MS, Easing::Linear, OnComplete::Remove);
    }

    /// Where a window that grows, or is held under one that does, is drawn for someone at `pose`.
    pub(crate) fn carry_leaving(&mut self) {
        let poses: Vec<(String, Pose)> = self.outputs.iter().map(|s| (s.name().to_string(), *self.body_of(s.name()).pose())).collect();
        for (_, (transform, leaving)) in self.world.query_mut::<(&mut Transform, &Leaving)>() {
            let Some((_, pose)) = poses.iter().find(|(name, _)| *name == leaving.output) else { continue };
            let now = Drawn { opacity: leaving.drawn.opacity * leaving.left.clamp(0.0, 1.0), ..leaving.drawn.carried(&leaving.from, pose) };
            AnimSnapshot::from(now).apply_to(transform);
        }
    }

    /// For `scene_state`: the window that is opening on the glass.
    pub(crate) fn opening_report(&self) -> Option<u32> {
        let mut query = self.world.query::<(&Opening, &WaylandSurface)>();
        query.iter().find(|(_, (opening, _))| opening.0.grows()).map(|(_, (_, surface))| surface.window_id)
    }
}
