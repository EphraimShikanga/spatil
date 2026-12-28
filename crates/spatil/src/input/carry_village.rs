//! A whole workspace in your hands: a small model of it, held by its name.

use cgmath::{Quaternion, Rad, Rotation3, Vector3, Zero};
use hecs::Entity;
use smithay::utils::{Logical, Point};
use spatil_world::animation::Easing;
use spatil_world::body::{FLOOR_GAP, Family};
use spatil_world::placing::{Ground, MERGES};
use spatil_world::scenery::{Block, Sign, Spot, light_up, outline};
use spatil_world::village::Square;

use crate::input::drag::{Drag, DragKind, Held};
use crate::scene::animation::{AnimSnapshot, Tween};
use crate::scene::components::{Spring, Transform, Velocity, WaylandSurface};
use crate::state::SpatilState;
use crate::state::scenery::Light;

/// How large the model is.
const MODEL: f32 = 1.0 / 3.0;
/// How long it takes to shrink, and its name to slide into another's.
const CHANGES_MS: f32 = 330.0;
/// As near and as far as you hold one, in units.
const REACH: [f32; 2] = [3.2, 9.0];
/// How soon one from further away is there, per second.
const COMES: f32 = 9.0;
/// Between the model and its name over it.
const NAME_GAP: f32 = 0.06;
/// From how much further than where they become one another's ground starts to show.
const NEARS: f32 = 1.6;

pub(crate) struct Carried {
    pub number: u32,
    /// You were in it when you picked it up, so you stay with it.
    yours: bool,
    /// Its windows, and how each was drawn when you picked it up.
    stood: Vec<(Entity, AnimSnapshot)>,
    /// 0 at its real size, 1 as a model.
    small: f32,
    /// 0 with its own name, 1 with that name gone into another's.
    merged: f32,
    lands: Option<Ground<Entity>>,
}

impl Carried {
    pub(crate) fn has(&self, window: Entity) -> bool {
        self.stood.iter().any(|(w, _)| *w == window)
    }
}

impl SpatilState {
    fn carried_village(&self) -> Option<(&Drag, &Carried)> {
        let drag = self.drag.as_ref()?;
        match &drag.held {
            Held::Village(carried) => Some((drag, carried)),
            Held::Window(_) => None,
        }
    }

    pub(crate) fn village_in_hand(&self) -> Option<u32> {
        self.carried_village().map(|(_, c)| c.number)
    }

    /// Its windows are drawn small: a few frames a second will do.
    pub(crate) fn is_modelled(&self, window: Entity) -> bool {
        self.carried_village().is_some_and(|(_, c)| c.has(window))
    }

    /// Picks a village up by its name, caught at `at`.
    pub(crate) fn pick_up_village(&mut self, number: u32, at: Point<f64, Logical>, distance: f32) {
        if self.busy_with_a_window() || self.villages.village(number).is_none() {
            return;
        }
        let stood = self
            .villages
            .in_village(number)
            .into_iter()
            .filter(|window| !self.is_minimized(*window) && !self.is_raised(*window))
            .filter_map(|window| Some((window, AnimSnapshot::of(&*self.world.get::<&Transform>(window).ok()?))))
            .collect::<Vec<_>>();
        for (window, _) in &stood {
            let _ = self.world.remove_one::<Velocity>(*window);
            let _ = self.world.remove_one::<Spring>(*window);
            let _ = self.world.remove_one::<Tween>(*window);
        }
        let level = self.layout().floor_at(self.wgpu_state.body.pose().position.y);
        let carried = Carried { number, yours: self.village_here() == Some(number), stood, small: 0.0, merged: 0.0, lands: None };
        self.drag = Some(Drag::new(DragKind::Plane, Held::Village(carried), at, distance, level));
        self.hold_window();
    }

    /// Every frame: it shrinks, and comes within reach.
    pub(crate) fn tick_model(&mut self, dt_ms: f32) {
        let step = if self.config.animation.enabled { dt_ms / CHANGES_MS } else { 1.0 };
        let into = self.joining_in_sight().is_some();
        let Some(drag) = &mut self.drag else { return };
        let Held::Village(carried) = &mut drag.held else { return };
        carried.small = (carried.small + step).min(1.0);
        carried.merged = (carried.merged + if into { step } else { -step }).clamp(0.0, 1.0);
        let near = drag.depth.clamp(REACH[0], REACH[1]);
        drag.depth += (near - drag.depth) * if step < 1.0 { 1.0 - (-COMES * dt_ms / 1000.0).exp() } else { 1.0 };
    }

    /// Keeps the model where you hold it, and finds the ground it would stand on.
    pub(crate) fn hold_village(&mut self) {
        let layout = self.layout();
        let pose = *self.wgpu_state.body.pose();
        let Some((drag, carried)) = self.carried_village() else { return };
        let (number, at) = (carried.number, pose.position + pose.through(self.ahead_of(drag.cursor)) * drag.depth);
        let Some(first) = self.villages.village(number).and_then(|v| v.squares.first().copied()) else {
            return self.cancel_drag();
        };
        let middle = self.villages.middle(number).map_or(Vector3::zero(), |at| Vector3::new(at[0], 0.0, at[1]) * layout.radius());
        let middle = middle + Vector3::unit_y() * layout.foot(0);

        // Each as it stands in the village, from the middle of it; a maximized one as it was drawn.
        let real: Vec<(Entity, AnimSnapshot, AnimSnapshot)> = carried
            .stood
            .iter()
            .filter(|(window, _)| self.villages.address_of(*window).is_some_and(|a| a.village == number))
            .map(|(window, stood)| {
                let home = if self.is_maximized(*window) { None } else { self.home(*window) };
                (*window, *stood, home.unwrap_or(*stood))
            })
            .collect();
        let turn = |squares: &[Square]| squares.first().map_or(0.0, |s| s.heading - first.heading);
        let facing = Quaternion::from_angle_y(Rad(turn(&self.villages.turned(number, [0.0; 2], pose.heading))));
        // You hold it over its windows, which stand around the middle, not in it.
        let windows = real.iter().map(|(.., home)| home.translation - middle).fold(Vector3::zero(), |a, b| a + b);
        let windows = facing * windows * (MODEL / real.len().max(1) as f32);
        let floors = self.villages.windows().iter().filter(|(_, a)| a.village == number).map(|(_, a)| a.floor + 1).max().unwrap_or(1);
        let tall = floors as f32 * layout.storey * MODEL;
        let mut base = Vector3::new(at.x - windows.x, at.y - tall - NAME_GAP, at.z - windows.z);
        if let Family::Ground { floor, .. } = self.wgpu_state.family() {
            base.y = base.y.max(floor + FLOOR_GAP);
        }
        let lands = self.villages.put_down_village(number, layout.on_land(base), pose.heading, carried.lands.as_ref());
        let mut after = self.villages.clone();
        after.settle_village(number, &lands);

        let small = Easing::EaseOutCubic.apply(carried.small);
        for (window, stood, home) in real {
            let model = AnimSnapshot {
                translation: base + facing * (home.translation - middle) * MODEL,
                rotation: facing * home.rotation,
                scale: home.scale * MODEL,
                opacity: 1.0,
            };
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(window) {
                transform.translation = stood.translation + (model.translation - stood.translation) * small;
                transform.rotation = stood.rotation.slerp(model.rotation, small);
                transform.scale = stood.scale + (model.scale - stood.scale) * small;
            }
        }
        let Some(drag) = &mut self.drag else { return };
        (drag.hand, drag.after) = (Vector3::new(at.x, base.y + tall + NAME_GAP, at.z), Some(after));
        let Held::Village(carried) = &mut drag.held else { return };
        let joins = |lands: &Ground<Entity>| match lands {
            Ground::Clear(_) => None,
            Ground::Village(stays, _) => Some(*stays),
            Ground::Around(..) => Some(number),
        };
        let was = carried.lands.as_ref().and_then(joins);
        let is = joins(&lands);
        carried.lands = Some(lands);
        if let Some(village) = is.filter(|_| is != was) {
            self.standings.brighten(village);
        }
    }

    /// Lets go of it: every window grows back at its place, and you go with it if it was yours.
    pub(crate) fn put_village_down(&mut self, drag: &Drag, carried: &Carried) {
        let Some(lands) = &carried.lands else { return self.windows_back(carried) };
        let to = match lands {
            Ground::Village(stays, _) => *stays,
            _ => carried.number,
        };
        self.rearrange(None, |villages| villages.settle_village(carried.number, lands));
        self.windows_back(carried);
        if drag.carried || carried.yours {
            self.go_to_village(to);
        }
    }

    /// For scripts: the second becomes part of the first, and you go with it if you were there.
    pub(crate) fn join_villages(&mut self, stays: u32, other: u32) -> bool {
        let Some(near) = self.villages.middle(other).filter(|_| self.villages.village(stays).is_some() && stays != other) else {
            return false;
        };
        self.let_village_go(&[stays, other]);
        let here = self.village_here() == Some(other);
        let joined = self.rearrange(None, |villages| villages.join(stays, other, near));
        if joined && here {
            self.go_to_village(stays);
        }
        joined
    }

    /// For scripts: stands it with its middle at this point of the world, or as near as there is room.
    pub(crate) fn stand_village_at(&mut self, number: u32, x: f32, z: f32) -> bool {
        if self.villages.village(number).is_none() {
            return false;
        }
        self.let_village_go(&[number]);
        let here = self.village_here() == Some(number);
        let at = self.layout().on_land(Vector3::new(x, 0.0, z));
        let moved = self.rearrange(None, |villages| villages.move_village(number, &villages.moved(number, at)));
        if moved && here {
            self.go_to_village(number);
        }
        moved
    }

    fn let_village_go(&mut self, numbers: &[u32]) {
        if self.village_in_hand().is_some_and(|held| numbers.contains(&held)) {
            self.cancel_drag();
        }
    }

    /// Each window goes to the place it has.
    pub(crate) fn windows_back(&mut self, carried: &Carried) {
        for (window, _) in &carried.stood {
            if self.villages.has(*window) {
                self.go_home(*window, self.config.animation.open_ms);
                self.refit_at_home(*window);
            }
        }
    }

    /// The village it would become part of.
    pub(crate) fn joining(&self) -> Option<u32> {
        match self.carried_village()?.1.lands {
            Some(Ground::Village(stays, _)) => Some(stays),
            _ => None,
        }
    }

    /// The same, if its name is where you can see yours go into it.
    fn joining_in_sight(&self) -> Option<u32> {
        let stays = self.joining()?;
        let inside = |v: f32| (-0.95..=0.95).contains(&v);
        let mut seen = self.outputs.iter().flat_map(|slot| self.wgpu_state.name_middles(stays, &slot.camera));
        seen.any(|[x, y]| inside(x) && inside(y)).then_some(stays)
    }

    /// Its name, over the model or on its way into another's: where, and how much of it is left.
    pub(crate) fn name_in_hand(&self, signs: &[Sign]) -> Option<(Sign, f32)> {
        let (drag, carried) = self.carried_village()?;
        let into = self.joining().and_then(|stays| signs.iter().find(|s| s.village == stays && s.spot == Spot::Above)).map(|s| s.at);
        let merged = Easing::EaseInOutCubic.apply(carried.merged);
        let at = into.map_or(drag.hand, |into| drag.hand + (into - drag.hand) * merged);
        Some((Sign { village: carried.number, spot: Spot::Above, at, heading: 0.0 }, 1.0 - merged))
    }

    /// The ground it would stand on, and that of a village it comes near.
    pub(crate) fn ground_lights(&self) -> Vec<(Light, Vec<Block>, f32)> {
        let Some((drag, carried)) = self.carried_village() else { return Vec::new() };
        let (Some(after), Some(lands)) = (&drag.after, &carried.lands) else { return Vec::new() };
        let (layout, eye) = (self.layout(), self.wgpu_state.body.pose().position);
        let squares = |number: u32| after.village(number).map_or(Vec::new(), |v| v.squares.clone());
        let mut lights = Vec::new();
        if let Ground::Village(stays, at) = lands {
            let mut both = self.villages.village(*stays).map_or(Vec::new(), |v| v.squares.clone());
            both.extend(self.villages.turned(carried.number, *at, self.wgpu_state.body.pose().heading));
            lights.push((Light::Ground(None), outline(&layout, &both, eye), 1.0));
            return lights;
        }
        let own = squares(carried.number);
        lights.push((Light::Ground(None), outline(&layout, &own, eye), 1.0));
        if let Ground::Around(window, _) = lands
            && let (Some(home), Ok(held)) = (layout.home(after, *window), self.world.get::<&Transform>(*window))
        {
            lights.push((Light::Beside, light_up(&layout.window(&home, [held.scale.x, held.scale.y], 1.0)), 1.0));
        }
        let hand = match lands {
            Ground::Clear(squares) | Ground::Around(_, squares) => squares.as_slice(),
            Ground::Village(..) => &[],
        };
        for village in self.villages.villages().iter().filter(|v| v.number != carried.number) {
            let away = village.squares.iter().flat_map(|s| hand.iter().map(|h| h.distance(s.at))).fold(f32::MAX, f32::min);
            let near = ((MERGES * NEARS - away) / (MERGES * (NEARS - 1.0))).clamp(0.0, 1.0);
            if near > 0.0 {
                lights.push((Light::Ground(Some(village.number)), outline(&layout, &village.squares, eye), near));
            }
        }
        lights
    }

    pub(crate) fn village_drag_report(&self) -> Option<serde_json::Value> {
        let (drag, carried) = self.carried_village()?;
        let lands = match &carried.lands {
            Some(Ground::Village(stays, _)) => serde_json::json!({ "workspace": stays }),
            Some(Ground::Around(window, _)) => {
                serde_json::json!({ "with": self.world.get::<&WaylandSurface>(*window).ok().map(|s| s.window_id) })
            }
            Some(Ground::Clear(_)) => {
                let middle = drag.after.as_ref().and_then(|after| after.middle(carried.number));
                serde_json::json!({ "at": middle.map(|at| at.map(|v| v * self.layout().radius())) })
            }
            None => serde_json::Value::Null,
        };
        Some(serde_json::json!({
            "workspace": carried.number,
            "lands": lands,
            "hand": [drag.hand.x, drag.hand.y, drag.hand.z],
            "floor": drag.level,
        }))
    }
}
