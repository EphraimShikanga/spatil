//! The agent's phases, voice levels and complications; driven over IPC until an agent exists.

use spatil_hud::motion::{Tween, cubic_bezier};
use spatil_hud::time::curve::EASE_IN_OUT;
use spatil_hud::motion::Eased;

pub const MARKS: usize = 12;
const MARK_SAMPLE_MS: f32 = 40.0;
pub const THINK_STEP_MS: f32 = 500.0;
pub const DONE_MS: f32 = 1200.0;
/// A level set over IPC drives the marks for this long; after that the stand-in voice does.
const LEVEL_FRESH_MS: f32 = 1000.0;
/// `.arc{transition:stroke-dasharray .7s cubic-bezier(.3,.8,.2,1)}`
const ARC_MS: f32 = 700.0;
const ARC_CURVE: [f32; 4] = [0.3, 0.8, 0.2, 1.0];
const SWEEP_CURVE: [f32; 4] = [0.3, 0.85, 0.2, 1.0];

/// A sample conversation and its timers, standing in for the agent.
pub mod mock {
    pub const SAID: &str =
        "Group my terminal and browser into a research cluster, push it back, and bring my editor to me";
    pub const STEPS: [&str; 3] = [
        "Group kitty and Firefox into a new constellation, Research",
        "Push Research two layers back",
        "Bring Code (orb.wgsl) in front of you",
    ];
    pub const ANSWER: &str = "Done. Research is behind you, Code is in front.";
    pub const WORD_MS: f32 = 210.0;
    pub const THINK_MS: f32 = 1500.0;
    pub const STEP_MS: f32 = 1100.0;
    pub const WORK_MS: f32 = 3700.0;
    pub const ANSWER_MS: f32 = 4500.0;
}

/// What the stand-in conversation says. With no steps, it answers without a plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Script {
    pub said: String,
    pub steps: Vec<String>,
    pub answer: String,
}

impl Default for Script {
    fn default() -> Self {
        Self {
            said: mock::SAID.to_string(),
            steps: mock::STEPS.iter().map(|s| s.to_string()).collect(),
            answer: mock::ANSWER.to_string(),
        }
    }
}

/// The `vu` keyframes: dash length along a voice mark, in design units, per keyframe offset.
const VU_KEYS: [(f32, f32); 5] = [(0.0, 2.5), (0.3, 8.0), (0.55, 4.0), (0.8, 11.0), (1.0, 2.5)];
/// `.vu0`..`.vu3`: each mark's class is `(i * 7) % 4`.
const VU_SECONDS: [f32; 4] = [0.9, 1.15, 0.8, 1.3];
const VU_DELAY: [f32; 4] = [-0.2, -0.55, -0.1, -0.7];

/// A stand-in voice for mark `i` at `t` seconds into the phase, as a 0..1 level.
pub fn vu_level(i: usize, t: f32) -> f32 {
    let class = (i * 7) % 4;
    let p = ((t - VU_DELAY[class]) / VU_SECONDS[class]).rem_euclid(1.0);
    let k = VU_KEYS.windows(2).find(|w| p <= w[1].0).unwrap_or(&VU_KEYS[3..5]);
    let local = (p - k[0].0) / (k[1].0 - k[0].0);
    let dash = k[0].1 + (k[1].1 - k[0].1) * cubic_bezier(EASE_IN_OUT, local);
    (dash - 2.5) / 12.3
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentPhase {
    #[default]
    Idle,
    Listening,
    Thinking,
    WaitingForYou,
    Working { step: u32, total: u32 },
    Answering,
    Done,
}

impl AgentPhase {
    pub fn parse(name: &str, args: &[f32]) -> Option<Self> {
        let count = |i: usize| args.get(i).map_or(0, |v| v.max(0.0).round() as u32);
        Some(match name.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "idle" => Self::Idle,
            "listening" => Self::Listening,
            "thinking" => Self::Thinking,
            "waiting" | "waiting_for_you" | "waitingforyou" | "plan" => Self::WaitingForYou,
            "working" => Self::Working { step: count(0), total: count(1) },
            "answering" => Self::Answering,
            "done" => Self::Done,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Listening => "listening",
            Self::Thinking => "thinking",
            Self::WaitingForYou => "waiting",
            Self::Working { .. } => "working",
            Self::Answering => "answering",
            Self::Done => "done",
        }
    }

    /// Holding the orb only starts talking when nothing is mid-flight.
    pub fn can_talk(self) -> bool {
        matches!(self, Self::Idle | Self::Answering | Self::Done)
    }

    fn same_kind(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentEvent {
    Hold,
    Release,
    Cancel,
    DoIt,
    Change,
    Undo,
}

/// The user-driven edges of the phase machine; the agent drives the rest over IPC.
pub fn transition(phase: AgentPhase, event: AgentEvent, plan_len: usize) -> Option<AgentPhase> {
    use AgentEvent::*;
    use AgentPhase::*;
    match (phase, event) {
        (p, Hold) if p.can_talk() => Some(Listening),
        (Listening, Release) => Some(Thinking),
        (Listening, Cancel) => Some(Idle),
        (WaitingForYou, DoIt) => Some(Working { step: 0, total: plan_len as u32 }),
        (WaitingForYou, Change) => Some(Listening),
        (Answering, Undo) => Some(Done),
        _ => None,
    }
}

/// `cubic-bezier(.3,.85,.2,1)`, the Done sweep's curve.
pub fn sweep_curve(t: f32) -> f32 {
    cubic_bezier(SWEEP_CURVE, t)
}

/// Everything the orb shader needs from the agent for one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AgentLook {
    pub fold: f32,
    pub park: f32,
    pub voice: f32,
    pub tint: f32,
    pub dim: f32,
    pub step_alpha: f32,
    pub step_angle: f32,
    pub ring_hub: f32,
    pub solid_hub: f32,
    pub arc: f32,
    pub progress: f32,
    pub marks: [f32; MARKS],
    pub alert: f32,
    pub focus: f32,
}

#[derive(Default)]
pub struct AgentRuntime {
    phase: AgentPhase,
    phase_ms: f32,
    pub mic_level: f32,
    pub voice_level: f32,
    level: Eased,
    history: [f32; MARKS],
    sample_ms: f32,
    pub transcript: String,
    pub answer: String,
    pub plan: Vec<String>,
    pub script: Script,
    /// Set over IPC: shows the sample privacy rows.
    pub privacy: bool,
    /// Some app uses the microphone or camera (PipeWire).
    pub privacy_live: bool,
    pub focus: bool,
    pub alerts: u32,
    fold: Eased,
    park: Eased,
    voice: Eased,
    tint: Eased,
    dim: Eased,
    step: Eased,
    step_angle: f32,
    ring_hub: Eased,
    solid_hub: Eased,
    arc: Eased,
    progress: Tween,
    alert: Eased,
    focus_ring: Eased,
    privacy_light: Eased,
    /// The phase came from IPC, so the stand-in timeline keeps its hands off.
    scripted: bool,
    level_fresh_ms: f32,
    moves: bool,
}

impl AgentRuntime {
    pub fn phase(&self) -> AgentPhase {
        self.phase
    }

    /// A phase set from outside (IPC, the agent later): the stand-in timeline stops.
    pub fn script_phase(&mut self, phase: AgentPhase) {
        self.scripted = true;
        self.set_phase(phase);
    }

    pub fn set_phase(&mut self, phase: AgentPhase) {
        if !phase.same_kind(self.phase) {
            self.phase_ms = 0.0;
        }
        if matches!(phase, AgentPhase::Working { .. }) && !matches!(self.phase, AgentPhase::Working { .. }) {
            self.progress = Tween::new(0.0, ARC_MS, ARC_CURVE);
        }
        // The Done sweep starts with the hands at twelve, at full length.
        if phase == AgentPhase::Done && self.phase != AgentPhase::Done {
            self.park.snap(1.0);
            self.fold.snap(0.0);
        }
        if phase != self.phase {
            tracing::info!("agent: {} -> {}", self.phase.as_str(), phase.as_str());
        }
        self.phase = phase;
    }

    /// Hands the phase back to the stand-in timeline (the card's flow finishing).
    pub fn resume(&mut self, phase: AgentPhase) {
        self.scripted = false;
        self.set_phase(phase);
    }

    pub fn apply(&mut self, event: AgentEvent) -> bool {
        match transition(self.phase, event, self.plan.len()) {
            Some(next) => {
                if event == AgentEvent::Undo {
                    tracing::info!("agent: undo requested (placeholder; no agent yet)");
                }
                self.scripted = false;
                if next == AgentPhase::Listening {
                    self.transcript.clear();
                }
                self.set_phase(next);
                true
            }
            None => false,
        }
    }

    pub fn set_levels(&mut self, mic: f32, voice: f32) {
        self.mic_level = mic.clamp(0.0, 1.0);
        self.voice_level = voice.clamp(0.0, 1.0);
        self.level_fresh_ms = LEVEL_FRESH_MS;
    }

    pub fn set_transcript(&mut self, text: &str) {
        self.transcript = text.to_string();
    }

    pub fn set_answer(&mut self, text: &str) {
        self.answer = text.to_string();
    }

    pub fn set_plan(&mut self, lines: &[String]) {
        self.plan = lines.iter().filter(|l| !l.is_empty()).cloned().collect();
    }

    /// Puts another conversation in the stand-in's mouth, from the start.
    pub fn set_script(&mut self, script: Script) {
        self.script = script;
        self.transcript.clear();
        self.answer.clear();
        self.plan.clear();
    }

    fn live_level(&self) -> f32 {
        match self.phase {
            AgentPhase::Listening => self.mic_level,
            AgentPhase::Answering => self.voice_level,
            _ => 0.0,
        }
    }

    fn sample(&mut self, dt_ms: f32) {
        self.sample_ms += dt_ms;
        while self.sample_ms >= MARK_SAMPLE_MS {
            self.sample_ms -= MARK_SAMPLE_MS;
            self.history.rotate_right(1);
            self.history[0] = self.level.value.clamp(0.0, 1.0);
        }
    }

    /// Mark 0 (twelve) is live; mark i is the level i samples ago, so a voice runs clockwise.
    /// With no level source yet, the marks play fixed keyframes.
    pub fn marks(&self) -> [f32; MARKS] {
        if self.level_fresh_ms <= 0.0 {
            let t = self.phase_ms / 1000.0;
            return std::array::from_fn(|i| vu_level(i, t).clamp(0.0, 1.0));
        }
        let f = (self.sample_ms / MARK_SAMPLE_MS).clamp(0.0, 1.0);
        std::array::from_fn(|i| {
            let v = if i == 0 {
                self.level.value
            } else {
                self.history[i] + (self.history[i - 1] - self.history[i]) * f
            };
            v.clamp(0.0, 1.0)
        })
    }

    /// How lit the camera and microphone light is.
    pub fn privacy_light(&self) -> f32 {
        self.privacy_light.value.clamp(0.0, 1.0)
    }

    /// Its look changes by itself, as of the last tick.
    pub(crate) fn moves(&self) -> bool {
        use AgentPhase::*;
        self.moves || matches!(self.phase, Listening | Thinking | Answering | Done) || !self.scripted && matches!(self.phase, Working { .. })
    }

    pub fn tick(&mut self, dt_ms: f32, stiffness: f32, damping: f32) -> AgentLook {
        use AgentPhase::*;
        let dt = dt_ms / 1000.0;
        self.phase_ms += dt_ms;
        self.level_fresh_ms = (self.level_fresh_ms - dt_ms).max(0.0);
        if self.phase == Done && self.phase_ms >= DONE_MS {
            self.set_phase(Idle);
        }
        if !self.scripted {
            self.stand_in();
        }
        let phase = self.phase;
        let on = |b: bool| b as u8 as f32;
        let mut moves = false;
        let mut spring = |e: &mut Eased, target: f32| moves |= e.tick(target, stiffness, damping, dt);

        let live = self.live_level();
        spring(&mut self.level, live);
        spring(&mut self.fold, on(matches!(phase, Listening | Thinking | Answering)));
        spring(&mut self.voice, on(matches!(phase, Listening | Answering)));
        spring(&mut self.tint, on(phase == Answering));
        spring(&mut self.dim, on(phase == Thinking));
        spring(&mut self.step, on(phase == Thinking));
        spring(&mut self.ring_hub, on(matches!(phase, Listening | Thinking | WaitingForYou)));
        spring(&mut self.solid_hub, on(phase == Answering));
        spring(&mut self.arc, on(matches!(phase, Working { .. })));
        spring(&mut self.alert, on(self.alerts > 0));
        spring(&mut self.focus_ring, on(self.focus));
        spring(&mut self.privacy_light, on(self.privacy || self.privacy_live));
        if let Working { step, total } = phase {
            let fraction = if total == 0 { 0.0 } else { (step.min(total) as f32) / total as f32 };
            self.progress.set(fraction);
        }
        if phase == Done {
            self.park.snap(1.0 - sweep_curve(self.phase_ms / DONE_MS));
        } else {
            spring(&mut self.park, on(phase == WaitingForYou));
        }
        self.moves = moves | self.progress.tick(dt_ms);
        if phase == Thinking {
            let tick = (self.phase_ms / THINK_STEP_MS).floor() as u32 % MARKS as u32;
            self.step_angle = std::f32::consts::TAU * tick as f32 / MARKS as f32;
        }
        self.sample(dt_ms);

        let unit = |e: &Eased| e.value.clamp(0.0, 1.0);
        AgentLook {
            fold: unit(&self.fold),
            park: unit(&self.park),
            voice: unit(&self.voice),
            tint: unit(&self.tint),
            dim: unit(&self.dim),
            step_alpha: unit(&self.step),
            step_angle: self.step_angle,
            ring_hub: unit(&self.ring_hub),
            solid_hub: unit(&self.solid_hub),
            arc: unit(&self.arc),
            progress: self.progress.value().clamp(0.0, 1.0),
            marks: self.marks(),
            alert: unit(&self.alert),
            focus: unit(&self.focus_ring),
        }
    }

    /// The sample conversation: words arrive while listening, a plan after thinking, steps tick
    /// by while working, then the answer, then the sweep home.
    fn stand_in(&mut self) {
        use AgentPhase::*;
        match self.phase {
            Listening => {
                let words: Vec<&str> = self.script.said.split(' ').collect();
                let n = ((self.phase_ms / mock::WORD_MS) as usize).min(words.len());
                self.transcript = words[..n].join(" ");
            }
            Thinking => {
                self.transcript = self.script.said.clone();
                if self.phase_ms >= mock::THINK_MS {
                    if self.script.steps.is_empty() {
                        self.answer = self.script.answer.clone();
                        return self.set_phase(Answering);
                    }
                    if self.plan.is_empty() {
                        self.plan = self.script.steps.clone();
                    }
                    self.set_phase(WaitingForYou);
                }
            }
            Working { total, .. } => {
                let step = ((self.phase_ms / mock::STEP_MS) as u32).min(total);
                self.phase = Working { step, total };
                if self.phase_ms >= mock::WORK_MS {
                    if self.answer.is_empty() {
                        self.answer = self.script.answer.clone();
                    }
                    self.set_phase(Answering);
                }
            }
            Answering if self.phase_ms >= mock::ANSWER_MS => self.set_phase(Done),
            _ => {}
        }
    }

    pub fn report(&self) -> serde_json::Value {
        let (step, total) = match self.phase {
            AgentPhase::Working { step, total } => (Some(step), Some(total)),
            _ => (None, None),
        };
        serde_json::json!({
            "phase": self.phase.as_str(),
            "stand_in": !self.scripted,
            "phase_ms": self.phase_ms,
            "step": step,
            "total": total,
            "mic_level": self.mic_level,
            "voice_level": self.voice_level,
            "marks": self.marks(),
            "transcript": self.transcript,
            "answer": self.answer,
            "plan": self.plan,
            "privacy": self.privacy,
            "privacy_live": self.privacy_live,
            "focus": self.focus,
            "alerts": self.alerts,
        })
    }
}

#[cfg(test)]
#[path = "tests/agent.rs"]
mod tests;
