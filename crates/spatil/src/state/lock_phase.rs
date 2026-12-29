//! The ext-session-lock state machine, free of Wayland types so every transition is unit-tested.

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LockPhase {
    #[default]
    Unlocked,
    /// Back in front while a lock screen is still starting: nothing is shown and nobody hears
    /// input, so the desktop doesn't flash before the lock. Nothing is locked yet.
    Covered,
    /// Lock frames are being drawn; `locked` is not sent yet.
    Locking,
    Locked,
    /// The locker died or was killed: solid colour until a new locker locks and unlocks.
    LockedWithoutLocker,
}

impl LockPhase {
    pub fn is_locked(self) -> bool {
        self != Self::Unlocked
    }

    /// A lock is there or being drawn, and only an unlock ends it.
    pub fn is_held(self) -> bool {
        !matches!(self, Self::Unlocked | Self::Covered)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unlocked => "unlocked",
            Self::Covered => "covered",
            Self::Locking => "locking",
            Self::Locked => "locked",
            Self::LockedWithoutLocker => "locked_without_locker",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockDecision {
    /// Drop the `SessionLocker`: smithay sends `finished`.
    Refuse,
    /// Keep the `SessionLocker` until every output has presented a lock frame.
    Wait,
    /// Nothing of the session is on screen already: `SessionLocker::lock()` now.
    ConfirmNow,
}

/// A new `ext_session_lock_manager_v1.lock`. `blank` is true when no output can show
/// session content (no outputs, or all inactive: VT switched away, disconnected).
pub fn on_lock_request(phase: LockPhase, blank: bool) -> (LockPhase, LockDecision) {
    match phase {
        LockPhase::Unlocked | LockPhase::Covered if blank => (LockPhase::Locked, LockDecision::ConfirmNow),
        LockPhase::Unlocked | LockPhase::Covered => (LockPhase::Locking, LockDecision::Wait),
        LockPhase::LockedWithoutLocker => (LockPhase::Locked, LockDecision::ConfirmNow),
        LockPhase::Locking | LockPhase::Locked => (phase, LockDecision::Refuse),
    }
}

/// After a backend presented a frame; `all_presented` once every output has shown a lock frame.
pub fn on_presented(phase: LockPhase, all_presented: bool) -> (LockPhase, bool) {
    match phase {
        LockPhase::Locking if all_presented => (LockPhase::Locked, true),
        other => (other, false),
    }
}

/// The current lock object is no longer alive (client crashed, disconnected or was killed).
pub fn on_locker_gone(phase: LockPhase) -> LockPhase {
    match phase {
        LockPhase::Locking | LockPhase::Locked => LockPhase::LockedWithoutLocker,
        other => other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockSource {
    /// `unlock_and_destroy` on the lock object that owns the session (it is dead afterwards).
    CurrentLocker,
    /// `unlock_and_destroy` on some other lock object: smithay still calls `unlock()`.
    OtherLock,
    /// logind's Unlock signal on our session.
    Logind,
}

pub fn on_unlock(phase: LockPhase, source: UnlockSource) -> LockPhase {
    match (phase, source) {
        (_, UnlockSource::Logind) => LockPhase::Unlocked,
        (LockPhase::Locked, UnlockSource::CurrentLocker) => LockPhase::Unlocked,
        // smithay posts InvalidUnlock before calling unlock(), so that client is gone.
        (LockPhase::Locking, UnlockSource::CurrentLocker) => LockPhase::LockedWithoutLocker,
        (phase, _) => phase,
    }
}

/// Who an `unlock()` came from, judged from every lock object's liveness before the request and
/// once the dispatch batch is done. The owner's
/// unlock_and_destroy is the only case where the held lock died and no other lock did; anything
/// else, including the locker crashing in the same batch, keeps the session locked.
pub fn unlock_source(held_before: bool, held_after: bool, another_died: bool) -> UnlockSource {
    if held_before && !held_after && !another_died { UnlockSource::CurrentLocker } else { UnlockSource::OtherLock }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRoute {
    Forward,
    VtSwitch,
    /// A volume, mic-mute or brightness binding: runs while locked.
    Media,
    SpawnLocker,
    /// The power key in "menu" mode: suspend.
    Suspend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockedKey {
    VtSwitch,
    Media,
    Lock,
    /// XF86PowerOff while the power key is Spatil's.
    Power,
    Other,
}

/// What a pressed key does while the session is locked; `None` when unlocked (normal routing).
pub fn locked_key(phase: LockPhase, key: LockedKey) -> Option<KeyRoute> {
    match (phase, key) {
        (LockPhase::Unlocked, _) => None,
        (_, LockedKey::VtSwitch) => Some(KeyRoute::VtSwitch),
        (_, LockedKey::Media) => Some(KeyRoute::Media),
        (_, LockedKey::Power) => Some(KeyRoute::Suspend),
        (LockPhase::LockedWithoutLocker, LockedKey::Lock) => Some(KeyRoute::SpawnLocker),
        _ => Some(KeyRoute::Forward),
    }
}

/// Whether a locker that just died is respawned: once per lock, then only by hand.
pub fn auto_respawn(already_respawned: bool) -> bool {
    !already_respawned
}

/// How long a lock screen that has exited may still turn out to have gone to the background.
pub const SPAWN_GRACE: Duration = Duration::from_secs(3);
/// How long one may run without locking.
pub const STUCK_AFTER: Duration = Duration::from_secs(10);

/// The lock screen Spatil started that has yet to lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Starting {
    pub waited: Duration,
    pub running: bool,
}

impl Starting {
    pub fn outcome(self) -> Outcome {
        match self.running {
            true if self.waited >= STUCK_AFTER => Outcome::Stuck,
            false if self.waited >= SPAWN_GRACE => Outcome::Failed,
            _ => Outcome::Waiting,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Waiting,
    /// It runs and doesn't lock: end it and start another.
    Stuck,
    /// It exited without locking.
    Failed,
}

/// Whether `lock_command` may be run now: never while a lock is held, and never beside a lock
/// screen that is still starting.
pub fn may_spawn_locker(phase: LockPhase, starting: Option<Starting>) -> bool {
    !matches!(phase, LockPhase::Locking | LockPhase::Locked)
        && starting.is_none_or(|s| s.outcome() == Outcome::Failed)
}

/// The configure size of a lock surface: the output's mode in logical pixels.
pub fn lock_surface_size(mode: (i32, i32), scale: f64) -> (u32, u32) {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let side = |v: i32| ((v.max(1) as f64 / scale).round() as u32).max(1);
    (side(mode.0), side(mode.1))
}

#[cfg(test)]
#[path = "../tests/state/lock_phase.rs"]
mod tests;
