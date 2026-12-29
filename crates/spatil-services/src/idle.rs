//! Spatil's own idle policy: dim, lock, screen off and suspend, and what input undoes.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Dim,
    Lock,
    ScreenOff,
    Suspend,
}

pub const ORDER: [Stage; 4] = [Stage::Dim, Stage::Lock, Stage::ScreenOff, Stage::Suspend];

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dim => "dim",
            Self::Lock => "lock",
            Self::ScreenOff => "screen_off",
            Self::Suspend => "suspend",
        }
    }

    fn index(self) -> usize {
        ORDER.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// Seconds of idle before each stage; 0 skips it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Plan {
    pub dim: u64,
    pub lock: u64,
    pub screen_off: u64,
    pub suspend_ac: u64,
    pub suspend_battery: u64,
    pub locked_screen_off: u64,
}

impl Plan {
    fn own(&self, stage: Stage, on_battery: bool) -> u64 {
        match stage {
            Stage::Dim => self.dim,
            Stage::Lock => self.lock,
            Stage::ScreenOff => self.screen_off,
            Stage::Suspend if on_battery => self.suspend_battery,
            Stage::Suspend => self.suspend_ac,
        }
    }

    /// When each stage runs, in idle seconds: its own time, but never before an earlier
    /// stage's, so a stage set sooner than the one before it runs right after it.
    pub fn times(&self, on_battery: bool) -> [Option<f64>; 4] {
        let mut floor = 0.0_f64;
        ORDER.map(|stage| match self.own(stage, on_battery) {
            0 => None,
            secs => {
                floor = floor.max(secs as f64);
                Some(floor)
            }
        })
    }
}

/// The world as the policy sees it this tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Facts {
    /// Seconds since the later of the last input and the end of the last hold.
    pub idle_s: f64,
    pub on_battery: bool,
    pub locked: bool,
    /// Seconds since the lock came up.
    pub locked_for_s: f64,
    /// An inhibitor counts or Keep awake is on: no stage runs.
    pub held: bool,
    pub keep_awake: bool,
    /// Another desktop is in front: the screen, its brightness and sleep are not ours.
    pub in_background: bool,
}

/// What the compositor is to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Dim,
    /// `restore`: back to the brightness from before the dim; false when the user changed it.
    Undim { restore: bool },
    Lock,
    ScreenOff,
    ScreenOn,
    Suspend,
    IdleHint(bool),
}

/// The countdown the dim shows: the next stage, and how much of the dim is left before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Countdown {
    pub next: Stage,
    pub left_s: f64,
    pub length_s: f64,
}

impl Countdown {
    /// The dial's level: the share of the dim still to go.
    pub fn level(&self) -> f32 {
        (self.left_s / self.length_s.max(1e-6)).clamp(0.0, 1.0) as f32
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Machine {
    reached: [bool; 4],
    hinted: bool,
    brightness_changed: bool,
}

impl Machine {
    pub fn has(&self, stage: Stage) -> bool {
        self.reached[stage.index()]
    }

    /// The last stage reached since the last input.
    pub fn stage(&self) -> Option<Stage> {
        ORDER.iter().rev().copied().find(|s| self.has(*s))
    }

    /// Nothing has run or been told since the last input, so input has nothing to undo.
    pub fn at_rest(&self) -> bool {
        *self == Self::default()
    }

    pub fn tick(&mut self, plan: &Plan, facts: &Facts) -> Vec<Act> {
        let mut out = Vec::new();
        if facts.in_background {
            return self.tick_in_background(plan, facts);
        }
        if facts.held {
            // Nothing is coming, so a countdown would be a lie.
            if self.has(Stage::Dim) {
                self.reached[Stage::Dim.index()] = false;
                out.push(Act::Undim { restore: !std::mem::take(&mut self.brightness_changed) });
                if self.hinted && self.stage().is_none() {
                    self.hinted = false;
                    out.push(Act::IdleHint(false));
                }
            }
            return out;
        }
        let times = plan.times(facts.on_battery);
        for stage in ORDER {
            if self.has(stage) {
                continue;
            }
            let due = times[stage.index()].is_some_and(|t| facts.idle_s >= t)
                || (stage == Stage::ScreenOff && locked_screen_off_due(plan, facts));
            // Locked, nothing shows the scene, so there is nothing to dim.
            if !due || (stage == Stage::Dim && facts.locked) {
                continue;
            }
            self.reached[stage.index()] = true;
            let act = match stage {
                Stage::Dim => Some(Act::Dim),
                Stage::Lock if facts.locked => None,
                Stage::Lock => Some(Act::Lock),
                Stage::ScreenOff => Some(Act::ScreenOff),
                Stage::Suspend => Some(Act::Suspend),
            };
            if let Some(act) = act {
                if !self.hinted {
                    self.hinted = true;
                    out.push(Act::IdleHint(true));
                }
                out.push(act);
            }
        }
        out
    }

    /// Only the lock runs. Idleness is still reported, so logind can tell.
    fn tick_in_background(&mut self, plan: &Plan, facts: &Facts) -> Vec<Act> {
        let mut out = Vec::new();
        if facts.held {
            return out;
        }
        let times = plan.times(facts.on_battery);
        let due = |stage: Stage| times[stage.index()].is_some_and(|t| facts.idle_s >= t);
        if !self.hinted && ORDER.into_iter().any(due) {
            self.hinted = true;
            out.push(Act::IdleHint(true));
        }
        if !self.has(Stage::Lock) && due(Stage::Lock) {
            self.reached[Stage::Lock.index()] = true;
            if !facts.locked {
                out.push(Act::Lock);
            }
        }
        out
    }

    /// The computer woke while another desktop is in front: the lock can run again. What was
    /// done to the screen before you left is undone by `input`, once you are back.
    pub fn input_in_background(&mut self) -> Vec<Act> {
        self.reached[Stage::Lock.index()] = false;
        self.reached[Stage::Suspend.index()] = false;
        if std::mem::take(&mut self.hinted) { vec![Act::IdleHint(false)] } else { Vec::new() }
    }

    /// Input: the stages not yet reached are cancelled and the reversible ones undone. The lock
    /// stays.
    pub fn input(&mut self) -> Vec<Act> {
        let mut out = Vec::new();
        if self.has(Stage::Dim) {
            out.push(Act::Undim { restore: !self.brightness_changed });
        }
        if self.has(Stage::ScreenOff) {
            out.push(Act::ScreenOn);
        }
        if self.hinted {
            out.push(Act::IdleHint(false));
        }
        *self = Self::default();
        out
    }

    /// The user set the brightness while dimmed: theirs is the level now.
    pub fn brightness_changed(&mut self) {
        if self.has(Stage::Dim) {
            self.brightness_changed = true;
        }
    }

    /// While dimmed and nothing later has run: the stage the dim leads to.
    pub fn countdown(&self, plan: &Plan, facts: &Facts) -> Option<Countdown> {
        if !self.has(Stage::Dim) || self.stage() != Some(Stage::Dim) || facts.locked || facts.in_background {
            return None;
        }
        let times = plan.times(facts.on_battery);
        let dim_at = times[Stage::Dim.index()]?;
        let (next, at) = ORDER[1..].iter().find_map(|s| times[s.index()].map(|t| (*s, t)))?;
        let length_s = at - dim_at;
        (length_s > 0.0).then(|| Countdown { next, left_s: (at - facts.idle_s).max(0.0), length_s })
    }

    /// The next stage to run and the idle second it runs at, for `idle_status`.
    pub fn next(&self, plan: &Plan, facts: &Facts) -> Option<(Stage, f64)> {
        if facts.held {
            return None;
        }
        let times = plan.times(facts.on_battery);
        if facts.in_background {
            let lock = times[Stage::Lock.index()].filter(|_| !self.has(Stage::Lock) && !facts.locked);
            return lock.map(|t| (Stage::Lock, t));
        }
        ORDER.iter().copied().filter(|s| !self.has(*s) && !(*s == Stage::Dim && facts.locked)).find_map(|s| {
            let own = times[s.index()];
            let locked = (s == Stage::ScreenOff && facts.locked && !facts.keep_awake && plan.locked_screen_off > 0)
                .then(|| facts.idle_s - facts.idle_s.min(facts.locked_for_s) + plan.locked_screen_off as f64);
            match (own, locked) {
                (Some(a), Some(b)) => Some((s, a.min(b))),
                (a, b) => a.or(b).map(|t| (s, t)),
            }
        })
    }
}

/// Locked: screen off after `locked_screen_off` of idle, counted from the later of the last
/// input and the lock coming up, unless Keep awake is on.
fn locked_screen_off_due(plan: &Plan, facts: &Facts) -> bool {
    facts.locked
        && !facts.keep_awake
        && plan.locked_screen_off > 0
        && facts.idle_s.min(facts.locked_for_s) >= plan.locked_screen_off as f64
}

#[cfg(test)]
#[path = "tests/idle.rs"]
mod tests;
