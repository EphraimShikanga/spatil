//! The world's memory on the page: undo, the timeline, places, and replaying the last 30 seconds.

use cgmath::{InnerSpace, Vector3};
use spatil_hud::world::memory::{Arrangement, InputLog, Place, Timeline, Undo};

use super::{GLIDE_STOP, HELD_LIFT, Pose, Scene, round3};

/// How far back a replay reaches, ms.
pub const REPLAY_MS: f64 = 30_000.0;
/// How long a replay takes to set the world back before playing, ms.
const REPLAY_LEAD_MS: f64 = 700.0;
/// Places nearer than this are the same place.
const SAME: f32 = 1e-3;

/// What the page did to the world, as a replay plays it back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Grab(usize),
    Hold(usize, [f32; 3]),
    Release { pane: usize, velocity: [f32; 3], moved: bool, minimized: bool },
    Restore(usize),
    Present(usize),
    Dismiss,
    Frame(usize),
    Unframe,
    Move(usize, [f32; 3]),
    Camera(Pose),
}

struct Replay {
    events: Vec<(f64, Event)>,
    next: usize,
    /// The log's time the replay starts from, and the clock time it plays from.
    from: f64,
    play_at: f64,
    /// The world as it stood when the replay began, which it returns to.
    back: Arrangement,
    camera: Pose,
}

pub struct Memory {
    start: Vec<Place>,
    undo: Undo,
    timeline: Timeline,
    log: InputLog<Event>,
    replay: Option<Replay>,
    /// While the timeline shows the past: the present it returns to.
    showing: Option<Arrangement>,
    /// The page's clock, ms, for what the scene logs.
    pub now: f64,
}

impl Memory {
    pub(super) fn new(start: Vec<Place>) -> Self {
        Self { start, undo: Undo::default(), timeline: Timeline::default(), log: InputLog::new(REPLAY_MS), replay: None, showing: None, now: 0.0 }
    }

    pub(super) fn set_start(&mut self, i: usize, place: Place) {
        if let Some(s) = self.start.get_mut(i) {
            *s = place;
        }
    }

    fn quiet(&self) -> bool {
        self.replay.is_some() || self.showing.is_some()
    }
}

fn same(a: &Place, b: &Place) -> bool {
    a.minimized == b.minimized && (a.yaw - b.yaw).abs() < 0.05 && a.home.iter().zip(b.home).all(|(x, y)| (x - y).abs() < SAME)
}

impl Scene {
    /// Where pane `i` rests now.
    pub fn place(&self, i: usize) -> Option<Place> {
        let p = self.panes.get(i)?;
        Some(Place { home: p.home.into(), yaw: p.yaw + p.turn.goal, minimized: p.minimized })
    }

    /// Sends pane `i` to `place` on its springs, letting go of it first.
    pub fn set_place(&mut self, i: usize, place: Place) {
        let Some(p) = self.panes.get_mut(i) else { return };
        p.held = None;
        p.glide = None;
        p.soft = false;
        p.lift.goal = 0.0;
        p.home = Vector3::from(place.home);
        p.home.y = p.home.y.max(0.0);
        p.minimized = place.minimized;
        p.fade.goal = if place.minimized { super::MINIMIZED_FADE } else { 1.0 };
        p.turn.goal = place.yaw - p.yaw;
        p.pos.set_goal(p.home);
    }

    /// Remembers that pane `i` stood at `before`, for undo.
    pub(super) fn remember(&mut self, i: usize, before: Place) {
        if !self.memory.quiet() {
            self.memory.undo.push(i as u32, before);
        }
    }

    pub(super) fn log(&mut self, event: Event) {
        if !self.memory.quiet() {
            self.memory.log.push(self.memory.now, event);
        }
    }

    /// Sets the clock that what the page does next is logged at.
    pub fn at(&mut self, now_ms: f64) {
        self.memory.now = now_ms;
    }

    /// Puts the last moved pane back; the pane, if there was one to undo.
    pub fn undo(&mut self) -> Option<usize> {
        if self.memory.quiet() {
            return None;
        }
        while let Some((id, before)) = self.memory.undo.pop() {
            let i = id as usize;
            if i < self.panes.len() && self.place(i).is_some_and(|now| !same(&now, &before)) {
                self.set_place(i, before);
                return Some(i);
            }
        }
        None
    }

    /// How many moves undo holds, rests the timeline holds, and inputs the log holds.
    pub fn memory_counts(&self) -> (usize, usize, usize) {
        (self.memory.undo.len(), self.memory.timeline.len(), self.memory.log.len())
    }

    pub fn can_undo(&self) -> bool {
        !self.memory.undo.is_empty()
    }

    /// The panes that stand somewhere other than where the page laid them out.
    pub fn arrangement(&self) -> Arrangement {
        (0..self.panes.len())
            .filter_map(|i| {
                let now = self.place(i)?;
                (!same(&now, self.memory.start.get(i)?)).then_some((i as u32, now))
            })
            .collect()
    }

    /// Sends pane `i` back where the page started it, on its spring or at once.
    pub fn send_home(&mut self, i: usize, at_once: bool) {
        if let Some(start) = self.memory.start.get(i).copied() {
            self.set_place(i, start);
            let p = &mut self.panes[i];
            if at_once {
                p.pos.place(p.home);
            }
        }
    }

    /// Sends every pane to its place in `arrangement`, and the rest to where they started.
    pub fn apply(&mut self, arrangement: &Arrangement) {
        for i in 0..self.panes.len() {
            let target = arrangement.iter().find(|(id, _)| *id as usize == i).map(|(_, p)| *p).or_else(|| self.memory.start.get(i).copied());
            if let (Some(target), Some(now)) = (target, self.place(i))
                && !same(&now, &target)
            {
                self.set_place(i, target);
                self.panes[i].thrown = arrangement.iter().any(|(id, _)| *id as usize == i);
            }
        }
    }

    /// The world has come to rest at `now_ms`: the timeline keeps how it stands.
    pub fn rested(&mut self, now_ms: f64) -> bool {
        if self.memory.quiet() || self.panes.iter().any(|p| p.held.is_some()) {
            return false;
        }
        let arrangement = self.arrangement();
        self.memory.timeline.record(now_ms, arrangement)
    }

    /// The first and last times the timeline holds, ms.
    pub fn timeline_span(&self) -> Option<(f64, f64)> {
        self.memory.timeline.span()
    }

    pub fn timeline_len(&self) -> usize {
        self.memory.timeline.len()
    }

    /// Shows the world as it rested at `t`, until `end_show`.
    pub fn show_time(&mut self, t: f64) {
        if self.memory.replay.is_some() {
            return;
        }
        if self.memory.showing.is_none() {
            self.memory.showing = Some(self.arrangement());
        }
        if let Some(past) = self.memory.timeline.at(t).cloned() {
            self.apply(&past);
        }
    }

    /// Returns from the past to now.
    pub fn end_show(&mut self) {
        if let Some(now) = self.memory.showing.take() {
            self.apply(&now);
        }
    }

    pub fn showing(&self) -> bool {
        self.memory.showing.is_some()
    }

    /// Plays back the last 30 seconds from `now_ms`; false if nothing happened in them.
    pub fn start_replay(&mut self, now_ms: f64) -> bool {
        if self.memory.quiet() {
            return false;
        }
        let from = now_ms - REPLAY_MS;
        let events: Vec<(f64, Event)> = self.memory.log.since(from).map(|(t, e)| (*t, *e)).collect();
        if events.is_empty() {
            return false;
        }
        let back = self.arrangement();
        let start = events[0].0;
        // The last rest before the first thing replayed: the world as that moment found it.
        let then = self.memory.timeline.at(start - 1.0).cloned().unwrap_or_default();
        let camera = self.rest;
        self.memory.replay = Some(Replay { events, next: 0, from: start, play_at: now_ms + REPLAY_LEAD_MS, back, camera });
        self.dismiss();
        self.apply(&then);
        true
    }

    /// Plays what is due by `now_ms`; false once the replay has ended.
    pub fn replay_step(&mut self, now_ms: f64) -> bool {
        let Some(r) = &mut self.memory.replay else { return false };
        let elapsed = now_ms - r.play_at;
        let mut due = Vec::new();
        while let Some(&(t, e)) = r.events.get(r.next) {
            if t - r.from > elapsed {
                break;
            }
            due.push(e);
            r.next += 1;
        }
        let done = r.next >= r.events.len();
        for e in due {
            self.play(e);
        }
        if done {
            self.stop_replay();
            return false;
        }
        true
    }

    /// Ends a replay: the world returns to how it stood when it began.
    pub fn stop_replay(&mut self) {
        let Some(r) = self.memory.replay.take() else { return };
        self.dismiss();
        self.apply(&r.back);
        self.camera_goal(r.camera);
    }

    pub fn replaying(&self) -> bool {
        self.memory.replay.is_some()
    }

    /// How far a replay has played, 0..1.
    pub fn replay_progress(&self) -> f32 {
        self.memory.replay.as_ref().map_or(0.0, |r| r.next as f32 / r.events.len().max(1) as f32)
    }

    fn play(&mut self, event: Event) {
        match event {
            Event::Grab(i) => {
                if let Some(p) = self.panes.get_mut(i) {
                    p.glide = None;
                    p.lift.goal = HELD_LIFT;
                }
            }
            Event::Hold(i, at) => {
                if let Some(p) = self.panes.get_mut(i) {
                    p.pos.place(Vector3::from(at));
                }
            }
            Event::Release { pane, velocity, moved, minimized } => {
                if minimized {
                    self.minimize(pane);
                    return;
                }
                let Some(p) = self.panes.get_mut(pane) else { return };
                p.lift.goal = 0.0;
                let v = Vector3::from(velocity);
                if !moved {
                    p.pos.set_goal(p.home);
                } else if v.magnitude() < GLIDE_STOP {
                    let home = self.rest_at(pane, self.panes[pane].pos.value());
                    let p = &mut self.panes[pane];
                    p.home = home;
                    p.pos.set_goal(home);
                } else {
                    p.glide = Some(v);
                }
            }
            Event::Restore(i) => self.restore(i),
            Event::Present(i) => self.present(i),
            Event::Dismiss => self.dismiss(),
            Event::Frame(i) => self.frame(i),
            Event::Unframe => self.unframe(),
            Event::Move(i, home) => {
                if let Some(mut place) = self.place(i) {
                    place.home = home;
                    place.minimized = false;
                    self.set_place(i, place);
                }
            }
            Event::Camera(pose) => self.camera_goal(pose),
        }
    }

    /// What the inspector shows of pane `i`.
    pub fn inspect(&self, i: usize) -> serde_json::Value {
        let Some(p) = self.panes.get(i) else { return serde_json::Value::Null };
        let at = self.placed(i);
        let eye = Vector3::from(self.pose().eye);
        let r3 = |v: Vector3<f32>| [round3(v.x), round3(v.y), round3(v.z)];
        serde_json::json!({
            "index": i,
            "title": p.title,
            "chapter": p.chapter,
            "status": format!("{:?}", p.status).to_lowercase(),
            "home": r3(p.home),
            "drawn_at": r3(at.pos),
            "size": [round3(p.size[0]), round3(p.size[1])],
            "pitch": round3(at.pitch),
            "yaw": round3(at.yaw),
            "opacity": round3(at.opacity),
            "distance": round3((at.pos - eye).magnitude()),
            "lift": round3(p.lift.value),
            "minimized": p.minimized,
            "held": p.held.is_some(),
            "gliding": p.glide.is_some(),
            "tethered_to": p.tether.map(|(parent, _)| parent),
            "casts_shadow": self.casts(i),
            "presented": self.presented == Some(i),
            "moved": self.memory.start.get(i).is_some_and(|s| self.place(i).is_some_and(|now| !same(&now, s))),
        })
    }

    /// What a bug bundle's scene part holds: every pane, the camera, and the world's memory.
    pub fn bundle(&self) -> serde_json::Value {
        let pose = self.pose();
        serde_json::json!({
            "mode": if self.is_aether() { "aether" } else { "strata" },
            "chapter": self.group,
            "camera": { "eye": pose.eye.map(round3), "pitch": round3(pose.pitch), "yaw": round3(pose.yaw), "fovy": round3(pose.fovy) },
            "viewport": self.viewport,
            "panes": (0..self.panes.len()).map(|i| self.inspect(i)).collect::<Vec<_>>(),
            "memory": {
                "undo": self.memory.undo.len(),
                "timeline": self.memory.timeline.len(),
                "log": self.memory.log.len(),
                "moved": self.arrangement().len(),
            },
        })
    }
}
