//! A window or a whole workspace in your hands: it goes where you go, until you put it down.

use std::time::{Duration, Instant};

use cgmath::{InnerSpace, Matrix, One, Quaternion, Rad, Rotation3, Vector3, Zero};
use hecs::Entity;
use smithay::input::keyboard::ModifiersState;
use smithay::utils::{Logical, Point};
use spatil_config::{Direction, Modifier};
use spatil_world::body::{FLOOR_GAP, Family};
use spatil_world::glass::Side;
use spatil_world::landing::Window;
use spatil_world::placing::{WIDTH, pull, stays_behind};
use spatil_world::scenery::{Block, light_up, thread};
use spatil_world::village::{Address, Destination, FLOORS, Stand, Villages, apart};

use crate::input::carry_village::Carried;
use crate::input::raycast::raycast_entity;
use crate::scene::animation::Tween;
use crate::scene::components::{Spring, Transform, Velocity, WaylandSurface};
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::scenery::Light;

pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

/// How far toward you a grabbed window lifts, in world units.
const HOVER_LIFT: f32 = 0.06;
/// As near as you can pull one.
const NEAREST: f32 = 0.3;

/// Anything faster is a stalled frame, not intent.
const MAX_THROW_SPEED: f32 = 12.0;
/// Slower than this when let go, in world units per second, is put down rather than thrown.
const THROWN: f32 = 1.5;
/// Held still this long, it is put down however fast it came.
const AT_REST: Duration = Duration::from_millis(100);

/// How soon a window follows what a place does to it, per second: a third of a second in all.
const SNAPS: f32 = 16.0;

/// How far a window on the glass is pulled before it comes away, in pixels.
const COMES_AWAY: f64 = 24.0;
/// The most of the view's height a window in your hands takes.
const IN_HAND: f32 = 0.5;

/// Pointer travel (host px) under which a press is still a tap.
pub const TAP_SLOP: f64 = 6.0;

/// This near a side of the monitors, in pixels, is pushing against it.
const EDGE: f64 = 2.0;
/// Let go of within this many seconds, a window is tiled on that side; after it you turn.
const TILES_FOR: f32 = 0.45;
/// How fast that turns you, in radians per second, and how many seconds it takes to get there.
const TURNS: f32 = 1.4;
const TURNS_AFTER: f32 = 0.4;
/// Held at the top or the bottom this many seconds, you go up or down a floor.
const FLOOR_AFTER: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    Plane,
    Depth,
}

pub(crate) enum Held {
    Window(Entity),
    Village(Carried),
}

/// A pull on a window on the glass, not far enough yet for it to come away.
pub(crate) struct Pull {
    entity: Entity,
    kind: DragKind,
    client: bool,
    from: Point<f64, Logical>,
    grabbed_at: Vector3<f32>,
}

pub(crate) struct Drag {
    pub kind: DragKind,
    pub(crate) held: Held,
    /// Started by the client's `xdg_toplevel.move`, so it lives in a pointer grab.
    pub client: bool,
    pub(super) cursor: Point<f64, Logical>,
    /// How far ahead of you the point you hold it by is.
    pub(super) depth: f32,
    /// From there to its middle: along your right, up and backwards.
    grip: Vector3<f32>,
    /// How it is turned from the way you face.
    rotation: Quaternion<f32>,
    velocity: Vector3<f32>,
    last_move: Instant,
    /// Where it would stand if you let go. None for a dialog.
    lands: Option<Destination<Entity>>,
    /// Everyone as they would stand then, and its own spot.
    pub(super) after: Option<Villages<Entity>>,
    spot: Option<Stand>,
    /// Where your hand has it, and what the place it would join makes of that.
    pub(super) hand: Vector3<f32>,
    drawn: Leaning,
    wants: Leaning,
    /// The floor it would stand on, and the one you are on.
    floor: u8,
    pub(super) level: u8,
    /// You walked, turned or changed floor with it.
    pub(super) carried: bool,
    /// Seconds against the left or right side, and against the top or bottom.
    against: [f32; 2],
    /// How large it is drawn in your hands, and how large it is on the way to be.
    size: f32,
    to_size: f32,
    /// The outputs whose focused windows went back to their places for this.
    pub(super) over: Vec<String>,
}

/// How far a window is from where you hold it, and how it is turned from there.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Leaning {
    by: Vector3<f32>,
    turn: Quaternion<f32>,
}

impl Leaning {
    const NONE: Self = Self { by: Vector3::new(0.0, 0.0, 0.0), turn: Quaternion::new(1.0, 0.0, 0.0, 0.0) };

    fn towards(self, wants: Self, part: f32) -> Self {
        Self { by: self.by + (wants.by - self.by) * part, turn: self.turn.nlerp(wants.turn, part) }
    }
}

pub(crate) fn held(modifier: Modifier, mods: &ModifiersState) -> bool {
    match modifier {
        Modifier::Ctrl => mods.ctrl,
        Modifier::Alt => mods.alt,
        Modifier::Shift => mods.shift,
        Modifier::Logo => mods.logo,
    }
}

impl Drag {
    pub(super) fn new(kind: DragKind, held: Held, cursor: Point<f64, Logical>, depth: f32, level: u8) -> Self {
        Self {
            kind,
            held,
            client: false,
            cursor,
            depth: depth.max(NEAREST),
            grip: Vector3::zero(),
            rotation: Quaternion::one(),
            velocity: Vector3::zero(),
            last_move: Instant::now(),
            lands: None,
            after: None,
            spot: None,
            hand: Vector3::zero(),
            drawn: Leaning::NONE,
            wants: Leaning::NONE,
            floor: level,
            level,
            carried: false,
            against: [0.0; 2],
            size: 1.0,
            to_size: 1.0,
            over: Vec::new(),
        }
    }

    pub fn window(&self) -> Option<Entity> {
        match self.held {
            Held::Window(window) => Some(window),
            Held::Village(_) => None,
        }
    }

    /// Pulls it nearer by so much, or pushes it away.
    fn push(&mut self, nearer: f32) {
        self.depth = (self.depth - nearer).max(NEAREST);
    }
}

impl SpatilState {
    fn modifier_held(&self, modifier: Modifier) -> bool {
        self.seat
            .get_keyboard()
            .is_some_and(|keyboard| held(modifier, &keyboard.modifier_state()))
    }

    pub fn world_modifier_held(&self) -> bool {
        self.modifier_held(self.config.input.modifier())
    }

    pub fn world_is_modal(&self) -> bool {
        self.fullscreen_window().is_some()
    }

    /// False when the press isn't ours, so the caller forwards it to the client.
    pub fn begin_drag(&mut self, button: u32, cursor: Point<f64, Logical>) -> bool {
        if !self.world_modifier_held() || self.world_is_modal() {
            return false;
        }
        let kind = match button {
            BTN_LEFT => DragKind::Plane,
            BTN_RIGHT => DragKind::Depth,
            _ => return false,
        };
        let Some(hit) = raycast_entity(self, cursor) else { return false };
        self.pull_or_drag(kind, self.window_entity(hit.entity), hit.world_hit, cursor, false)
    }

    /// The client's `xdg_toplevel.move`: it is held by where the cursor's ray passes its middle.
    pub fn begin_client_move(&mut self, entity: Entity, cursor: Point<f64, Logical>) -> bool {
        let Ok(position) = self.world.get::<&Transform>(entity).map(|t| t.translation) else {
            return false;
        };
        let pose = self.wgpu_state.body.pose();
        let depth = (position - pose.position).dot(pose.forward());
        let grabbed_at = pose.position + pose.through(self.ahead_of(cursor)) * depth;
        self.pull_or_drag(DragKind::Plane, entity, grabbed_at, cursor, true)
    }

    fn pull_or_drag(&mut self, kind: DragKind, entity: Entity, grabbed_at: Vector3<f32>, cursor: Point<f64, Logical>, client: bool) -> bool {
        if !self.on_glass(entity) {
            return self.start_drag(kind, entity, grabbed_at, cursor, client);
        }
        self.pull = Some(Pull { entity, kind, client, from: cursor, grabbed_at });
        self.focus_entity(entity);
        true
    }

    fn start_drag(&mut self, kind: DragKind, entity: Entity, grabbed_at: Vector3<f32>, cursor: Point<f64, Logical>, client: bool) -> bool {
        let Ok((position, rotation)) = self.world.get::<&Transform>(entity).map(|t| (t.translation, t.rotation)) else {
            return false;
        };
        let pose = *self.wgpu_state.body.pose();
        let to_you = pose.axes().transpose();
        let grip = to_you * (position - grabbed_at);
        let layout = self.layout();
        let address = self.villages.address_of(entity);
        let _ = self.world.remove_one::<Velocity>(entity);
        let _ = self.world.remove_one::<Spring>(entity);
        let _ = self.world.remove_one::<Tween>(entity);
        let depth = -(to_you * (grabbed_at - pose.position)).z;
        let dialog = self.is_dialog(entity);
        let view = 2.0 * depth * (self.wgpu_state.eye.fovy / 2.0).to_radians().tan();
        let height = self.true_size(entity).map_or(0.0, |size| size[1]);
        self.drag = Some(Drag {
            client,
            grip: grip + Vector3::unit_z() * HOVER_LIFT,
            to_size: if dialog { 1.0 } else { (view * IN_HAND / height.max(1e-3)).min(1.0) },
            rotation: Quaternion::from_angle_y(Rad(-pose.heading)) * rotation,
            hand: position,
            floor: address.map_or(layout.floor_at(position.y), |a| a.floor),
            ..Drag::new(kind, Held::Window(entity), cursor, depth, layout.floor_at(pose.position.y))
        });
        if !dialog {
            self.clear_the_way(cursor);
        }
        self.hold_window();
        self.focus_entity(entity);
        true
    }

    /// What is on the glass where you carry something goes back to its places, so you can see
    /// where to put it.
    fn clear_the_way(&mut self, cursor: Point<f64, Logical>) {
        let output = self.glass_at(cursor);
        if self.clear_glass(&output)
            && let Some(drag) = &mut self.drag
        {
            drag.over.push(output);
        }
    }

    /// A window's size at its place.
    fn true_size(&self, entity: Entity) -> Option<[f32; 2]> {
        let size = self.world.get::<&WaylandSurface>(entity).ok()?.size;
        let scale = self.drawn_size(entity, size);
        Some([scale.x, scale.y])
    }

    pub fn update_drag(&mut self, cursor: Point<f64, Logical>) -> bool {
        if let Some(pull) = &self.pull {
            let by = cursor - pull.from;
            if by.x.hypot(by.y) < COMES_AWAY {
                return true;
            }
            if let Some(pull) = self.pull.take() {
                self.start_drag(pull.kind, pull.entity, pull.grabbed_at, pull.from, pull.client);
            }
        }
        if self.carrying() {
            self.clear_the_way(cursor);
        }
        let to = self.ahead_of(cursor);
        let Some(from) = self.drag.as_ref().map(|d| self.ahead_of(d.cursor)) else {
            return false;
        };
        let pose = *self.wgpu_state.body.pose();
        let Some(drag) = &mut self.drag else { return false };
        let down = (cursor - drag.cursor).y as f32;
        drag.cursor = cursor;
        if drag.kind == DragKind::Depth {
            drag.push(-down * self.config.input.drag_depth_speed);
        } else {
            let now = Instant::now();
            let dt = now.duration_since(drag.last_move).as_secs_f32();
            if dt > 1e-4 {
                drag.velocity = (pose.through(to) - pose.through(from)) * drag.depth / dt;
                drag.last_move = now;
            }
        }
        self.hold_window();
        true
    }

    /// Keeps what you hold where you hold it, and finds the place it would land on.
    pub(crate) fn hold_window(&mut self) {
        let Some(drag) = &self.drag else { return };
        let Some(entity) = drag.window() else { return self.hold_village() };
        let was = drag.floor;
        let pose = *self.wgpu_state.body.pose();
        let grip = Vector3::new(drag.grip.x * drag.size, drag.grip.y * drag.size, drag.grip.z);
        let mut at = pose.position + pose.through(self.ahead_of(drag.cursor)) * drag.depth + pose.axes() * grip;
        let drawn_at = drag.size;
        let rotation = Quaternion::from_angle_y(Rad(pose.heading)) * drag.rotation;
        let Some([width, height]) = self.true_size(entity).map(|size| size.map(|side| side * drawn_at)) else {
            self.drag = None;
            return;
        };
        if let Family::Ground { floor, .. } = self.wgpu_state.family() {
            at.y = at.y.max(floor + FLOOR_GAP + height / 2.0);
        }
        if !self.is_dialog(entity) {
            let layout = self.layout();
            let floor = layout.floor_from(at.y, was);
            let spot = layout.on_land(at);
            let lands = self.villages.put_down(entity, spot, floor, pose.heading, self.drag.as_ref().and_then(|d| d.lands.as_ref()), &self.distances());
            let landing = self.villages.landing(entity, lands);
            let wants = landing.as_ref().map_or(Leaning::NONE, |(after, stand)| self.leaning(after, entity, stand, at, rotation));
            self.joined_or_left(entity, landing.as_ref());
            let (after, spot) = landing.unzip();
            if let Some(drag) = &mut self.drag {
                (drag.floor, drag.lands, drag.after, drag.spot, drag.wants) = (floor, Some(lands), after, spot, wants);
            }
        }
        let Some(drag) = &mut self.drag else { return };
        drag.hand = at;
        if !self.config.animation.enabled {
            drag.drawn = drag.wants;
        }
        let drawn = drag.drawn;
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            (transform.translation, transform.rotation) = (at + drawn.by, drawn.turn * rotation);
            (transform.scale.x, transform.scale.y) = (width, height);
        }
    }

    /// What the place a window would stand in makes of where you hold it: turned its way, and not
    /// quite as far out.
    fn leaning(&self, after: &Villages<Entity>, entity: Entity, stand: &Stand, at: Vector3<f32>, rotation: Quaternion<f32>) -> Leaning {
        let Some(address) = after.address_of(entity) else { return Leaning::NONE };
        let layout = self.layout();
        let from = layout.on_land(at);
        let (away, next) = (apart(stand.at, from), after.next_place(address, from));
        let home = layout.stand(stand);
        let back = Vector3::new(home.foot.x - at.x, 0.0, home.foot.z - at.z);
        let by = if away > 1e-3 { back * (stays_behind(away, next) / away) } else { Vector3::zero() };
        let turn = home.pose().rotation() * rotation.conjugate();
        let turn = if turn.s < 0.0 { -turn } else { turn };
        Leaning { by, turn: Quaternion::one().nlerp(turn, pull(away, next)) }
    }

    /// The first moment it would join a village, or no longer would: those beside it notice.
    fn joined_or_left(&mut self, entity: Entity, after: Option<&(Villages<Entity>, Stand)>) {
        let Some((before, spot_before)) = self.drag.as_mut().and_then(|d| d.after.take().zip(d.spot.take())) else { return };
        let Some((after, spot)) = after else { return };
        let village = |villages: &Villages<Entity>| villages.address_of(entity).map(|a| a.village);
        let (was, is) = (village(&before), village(after));
        if was == is {
            return;
        }
        if was.is_some() {
            self.give_way(&before, entity, &spot_before, false);
        }
        if let Some(village) = is {
            self.give_way(after, entity, spot, true);
            self.standings.brighten(village);
        }
    }

    /// Everyone as they would stand if you let go now.
    pub(crate) fn everyone_after(&self) -> &Villages<Entity> {
        self.drag.as_ref().and_then(|d| d.after.as_ref()).unwrap_or(&self.villages)
    }

    pub(crate) fn holding(&self, entity: Entity) -> bool {
        match self.drag.as_ref().map(|d| &d.held) {
            Some(Held::Window(window)) => *window == entity,
            Some(Held::Village(carried)) => carried.has(entity),
            None => false,
        }
    }

    /// A drag or a pull the app asked for.
    pub(super) fn client_drag(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.client) || self.pull.as_ref().is_some_and(|p| p.client)
    }

    /// Something you can walk with is in your hands: anything but a dialog.
    pub(crate) fn carrying(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| !d.window().is_some_and(|w| self.is_dialog(w))) && !self.world_is_modal()
    }

    pub(crate) fn carried(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.carried = true;
        }
    }

    /// The ground you stand on: upstairs, while you carry a window there.
    pub(crate) fn standing_family(&self) -> Family {
        let level = self.drag.as_ref().filter(|_| self.carrying()).map_or(0, |d| d.level);
        match self.wgpu_state.family() {
            Family::Ground { floor, eye } => Family::Ground { floor, eye: eye + level as f32 * self.layout().storey },
            Family::Open => Family::Open,
        }
    }

    /// Every frame: a window pushed against a side turns you; held at the top or the bottom, it
    /// takes you up or down a floor.
    pub(crate) fn tick_carrying(&mut self, dt_ms: f32) -> Next {
        if !self.carrying() {
            return Next::Rest;
        }
        self.carry_on(dt_ms);
        Next::Now
    }

    fn carry_on(&mut self, dt_ms: f32) {
        let dt = dt_ms / 1000.0;
        let animated = self.config.animation.enabled;
        if let Some(drag) = &mut self.drag {
            let part = if animated { 1.0 - (-SNAPS * dt).exp() } else { 1.0 };
            drag.drawn = drag.drawn.towards(drag.wants, part);
            drag.size += (drag.to_size - drag.size) * part;
        }
        self.tick_model(dt_ms);
        let Some(at) = self.drag.as_ref().map(|d| d.cursor) else { return };
        let [aside, up] = self.pushing(at);
        // A village stands on the ground: there is no floor to take it to.
        let up = if self.village_in_hand().is_some() { 0 } else { up };
        let Some(drag) = &mut self.drag else { return };
        drag.against[0] = if aside != 0 { drag.against[0] + dt } else { 0.0 };
        drag.against[1] = if up != 0 { drag.against[1] + dt } else { 0.0 };
        let wait = if drag.window().is_some() { TILES_FOR } else { 0.0 };
        let turn = aside as f32 * TURNS * ((drag.against[0] - wait) / TURNS_AFTER).clamp(0.0, 1.0) * dt;
        let was = drag.level;
        if drag.against[1] >= FLOOR_AFTER {
            drag.against[1] = 0.0;
            drag.level = (was as i8 + up).clamp(0, FLOORS as i8 - 1) as u8;
        }
        let climbed = drag.level as f32 - was as f32;
        if turn != 0.0 {
            self.carried();
            self.look_by(turn, 0.0);
        }
        if climbed != 0.0 {
            self.carried();
            let family = self.standing_family();
            let by = climbed * self.layout().storey;
            self.wgpu_state.body.rise(by, family);
        }
    }

    /// The side of the glass the window in your hands is tiled on if you let go now.
    fn tiles_on(&self) -> Option<(String, Side)> {
        let drag = self.drag.as_ref().filter(|d| d.kind == DragKind::Plane && d.against[0] < TILES_FOR)?;
        let window = drag.window()?;
        let side = match self.pushing(drag.cursor)[0] {
            1 => Side::Right,
            -1 => Side::Left,
            _ => return None,
        };
        (self.carrying() && self.villages.has(window)).then(|| (self.glass_at(drag.cursor), side))
    }

    /// Which sides of all the monitors together the pointer is against: right and up are 1.
    fn pushing(&self, at: Point<f64, Logical>) -> [i8; 2] {
        let Some(here) = self.outputs.at(at).map(|s| s.rect().to_f64()) else { return [0, 0] };
        let beyond = |x: f64, y: f64| !self.outputs.iter().any(|s| s.rect().to_f64().contains((x, y)));
        let (left, top) = (here.loc.x, here.loc.y);
        let (right, bottom) = (left + here.size.w, top + here.size.h);
        let against = |near: bool, x: f64, y: f64| (near && beyond(x, y)) as i8;
        [
            against(at.x >= right - EDGE, right + EDGE, at.y) - against(at.x <= left + EDGE, left - EDGE, at.y),
            against(at.y <= top + EDGE, at.x, top - EDGE) - against(at.y >= bottom - EDGE, at.x, bottom + EDGE),
        ]
    }

    pub fn end_drag(&mut self) -> bool {
        if self.pull.take().is_some() {
            return true;
        }
        self.hold_window();
        let side = self.tiles_on();
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let entity = match &drag.held {
            Held::Window(window) => *window,
            Held::Village(carried) => {
                self.put_village_down(&drag, carried);
                return true;
            }
        };
        if let Some((output, side)) = side {
            self.tile_beside(&output, entity, side);
            return true;
        }
        let Ok(at) = self.world.get::<&Transform>(entity).map(|t| t.translation) else {
            return true;
        };
        let Some(lands) = drag.lands else {
            let back = self.wgpu_state.body.pose().axes().z * HOVER_LIFT;
            if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
                transform.translation = at - back;
            }
            self.repin_dialog(entity);
            return true;
        };
        let speed = drag.velocity.magnitude();
        let throw = match drag.last_move.elapsed() < AT_REST {
            true => drag.velocity * (MAX_THROW_SPEED / speed.max(MAX_THROW_SPEED)),
            false => Vector3::zero(),
        };
        let thrown = (speed > THROWN && !throw.is_zero()).then(|| self.thrown_to(entity, at, throw)).flatten();
        let home = |villages: &Villages<Entity>| (villages.address_of(entity), villages.stand_of(entity));
        let was = home(&self.villages);
        let beside = match lands {
            Destination::Together { with, .. } => self.villages.stand_of(with).map(|stand| (with, self.layout().stand(&stand))),
            _ => None,
        };
        let id = self.world.get::<&WaylandSurface>(entity).ok().map(|s| s.window_id);
        let at_it = self.wgpu_state.body.place().window == id;
        let before_it = at_it && !self.stood_back_from(entity);
        // It has left its group for a place in the world.
        self.glasses.forget(entity);
        self.settle_at(entity, thrown.map_or(lands, Destination::Place));
        self.spring_home(entity, throw);

        let left = at_it && home(&self.villages) != was;
        // Two windows that needed more room glided off together: you go along.
        let glided = beside.is_some_and(|(with, stood)| self.layout().home(&self.villages, with) != Some(stood));
        if thrown.is_none() && (drag.carried || left && before_it || glided) {
            self.land_on(entity);
        } else if left {
            self.wgpu_state.body.stay_behind();
        }
        true
    }

    /// Lets go of a window something else needs: it goes back to its place.
    pub(crate) fn cancel_drag(&mut self) {
        if let Some(pull) = self.pull.take() {
            self.keep_the_button(pull.kind, pull.client);
        }
        self.put_line_back();
        let Some(drag) = self.let_go_of() else { return };
        match &drag.held {
            Held::Window(window) => self.go_home(*window, self.config.animation.open_ms),
            Held::Village(carried) => self.windows_back(carried),
        }
        for output in &drag.over {
            self.glasses.come_back(output);
        }
        self.settle_glass();
    }

    /// A window that closes in your hands is simply gone.
    pub(crate) fn drop_drag_of(&mut self, entity: Entity) {
        if let Some(pull) = self.pull.take_if(|pull| pull.entity == entity) {
            self.keep_the_button(pull.kind, pull.client);
        }
        if self.drag.as_ref().is_some_and(|d| d.window() == Some(entity)) {
            self.let_go_of();
        }
    }

    /// Without the button that is still down: its release is nobody's.
    fn let_go_of(&mut self) -> Option<Drag> {
        let drag = self.drag.take()?;
        self.keep_the_button(drag.kind, drag.client);
        Some(drag)
    }

    fn keep_the_button(&mut self, kind: DragKind, client: bool) {
        if !client {
            self.travel.keep_button(if kind == DragKind::Plane { BTN_LEFT } else { BTN_RIGHT });
        }
    }

    /// The next free place in its own village the way it was thrown.
    fn thrown_to(&self, entity: Entity, from: Vector3<f32>, throw: Vector3<f32>) -> Option<Address> {
        let own = self.villages.address_of(entity)?.village;
        let size = self.true_size(entity)?;
        self.layout().nearest_free(&self.villages, from, size, Some(entity), Some(throw)).filter(|a| a.village == own)
    }

    fn spring_home(&mut self, entity: Entity, velocity: Vector3<f32>) {
        let Some(home) = self.home(entity).filter(|_| !self.config.reduced_motion()) else {
            return self.go_home(entity, self.config.animation.open_ms);
        };
        let spring = Spring {
            anchor: home.translation,
            facing: Some(home.rotation),
            size: Some(home.scale),
            stiffness: self.config.animation.spring_stiffness,
            damping: self.config.animation.spring_damping,
        };
        let _ = self.world.insert(entity, (Velocity::linear(velocity), spring));
    }

    /// What lights up for the window in your hands, and how strongly: where it would stand, the one
    /// it would move aside, the place it is coming near, and the thread from that to the window.
    pub(crate) fn landing_lights(&self) -> Vec<(Light, Vec<Block>, f32)> {
        let Some(drag) = &self.drag else { return Vec::new() };
        let Some(entity) = drag.window() else { return self.ground_lights() };
        if let Some((output, side)) = self.tiles_on() {
            return vec![(Light::Half(side), self.half_the_glass(&output, side), 1.0)];
        }
        let (Some(after), Some(stand), Some(lands), Ok(held), Some(size)) =
            (&drag.after, &drag.spot, drag.lands, self.world.get::<&Transform>(entity), self.true_size(entity))
        else {
            return Vec::new();
        };
        let layout = self.layout();
        let place = |stand: &Stand, size: [f32; 2]| layout.window(&layout.stand(stand), size, 1.0);
        let held = Window { centre: held.translation, rotation: held.rotation, size: [held.scale.x, held.scale.y], pixel: 1.0 };
        let mut there = place(stand, size);
        let mut lights = Vec::new();
        let address = after.address_of(entity);
        if address.is_none() {
            // On its own it stands right where you hold it: the light goes behind it, not over it.
            there.centre -= there.normal() * HOVER_LIFT;
        }
        lights.push((Light::Place(address), light_up(&there), 1.0));
        if let Destination::Together { with, .. } = lands
            && let (Some(now), Some(then)) = (layout.home(&self.villages, with), layout.home(after, with))
            && now != then
            && let Ok(other) = self.world.get::<&Transform>(with)
        {
            lights.push((Light::Beside, light_up(&layout.window(&then, [other.scale.x, other.scale.y], 1.0)), 1.0));
        }
        let from = layout.on_land(drag.hand);
        let own = self.villages.address_of(entity).zip(address).is_some_and(|(was, is)| was.village == is.village);
        if let Some((to, near)) = self.villages.coming_near(entity, from, drag.floor, &self.distances())
            && let Some((then, stand)) = self.villages.landing(entity, to)
        {
            let joined = address.is_some();
            let near = if joined { 1.0 } else { near };
            let window = if joined { there } else { place(&stand, size) };
            if !joined {
                lights.push((Light::Place(then.address_of(entity)), light_up(&window), near));
            }
            // Within its own village a window only changes places; the thread is for one out past it.
            let past = apart(stand.at, from) > WIDTH / 2.0;
            if let Some(thread) = thread(&window, &held).filter(|_| past || !own) {
                lights.push((Light::Thread, vec![thread], near));
            }
        }
        lights
    }

    /// What is in your hands and where it would land, for `scene_state`.
    pub(crate) fn drag_report(&self) -> serde_json::Value {
        let Some(drag) = &self.drag else { return serde_json::Value::Null };
        let Some(entity) = drag.window() else { return self.village_drag_report().unwrap_or_default() };
        let side = self.tiles_on().map(|(output, side)| {
            serde_json::json!({ "side": if side == Side::Left { "left" } else { "right" }, "output": output })
        });
        let lands = match drag.lands {
            _ if side.is_some() => side.unwrap_or_default(),
            Some(Destination::Place(address)) => serde_json::json!(address),
            Some(Destination::Together { with, floor, place, .. }) => {
                let with = self.world.get::<&WaylandSurface>(with).ok().map(|s| s.window_id);
                serde_json::json!({ "with": with, "floor": floor, "place": place })
            }
            Some(Destination::Alone(stand)) => serde_json::json!({ "alone": true, "floor": stand.floor }),
            Some(Destination::Village { .. }) | None => serde_json::Value::Null,
        };
        serde_json::json!({
            "window": self.world.get::<&WaylandSurface>(entity).ok().map(|s| s.window_id),
            "lands": lands,
            "hand": [drag.hand.x, drag.hand.y, drag.hand.z],
            "floor": drag.level,
        })
    }

    /// Signed wheel notches push a dragged window; false without a drag.
    pub fn wheel_depth(&mut self, steps: f32) -> bool {
        let steps = if self.config.input.invert_scroll { -steps } else { steps };
        let Some(drag) = &self.drag else {
            return false;
        };
        if !drag.client && !self.world_modifier_held() {
            return false;
        }
        if let Some(drag) = &mut self.drag {
            drag.push(steps * self.config.input.drag_depth_speed);
        }
        self.hold_window();
        true
    }

    pub fn move_focused_window(&mut self, direction: Direction) {
        if self.world_is_modal() {
            return;
        }
        let Some(entity) = self.focused_entity() else {
            return;
        };
        let Some(from) = self.villages.address_of(entity) else {
            return;
        };
        let Some(to) = self.villages.step(from, direction) else {
            return;
        };
        if self.settle_at(entity, Destination::Place(to)) {
            // Where it goes can only be seen with the glass clear.
            self.clear_glass_here();
            self.go_home(entity, self.config.animation.open_ms);
            self.land_on(entity);
        }
    }
}

#[cfg(test)]
#[path = "../tests/input/drag.rs"]
mod tests;
