//! The ext-session-lock state machine, free of Wayland types so every transition is unit-tested.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LockPhase {
    #[default]
    Unlocked,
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

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unlocked => "unlocked",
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
        LockPhase::Unlocked if blank => (LockPhase::Locked, LockDecision::ConfirmNow),
        LockPhase::Unlocked => (LockPhase::Locking, LockDecision::Wait),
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

pub const SPAWN_GRACE: Duration = Duration::from_secs(3);

/// Whether `lock_command` may be spawned now: not while a live locker holds the session, and
/// not again while one spawned within `SPAWN_GRACE` has yet to lock.
pub fn may_spawn_locker(phase: LockPhase, last_spawn: Option<Instant>, now: Instant) -> bool {
    let pending = last_spawn.is_some_and(|at| now.saturating_duration_since(at) < SPAWN_GRACE);
    match phase {
        LockPhase::Unlocked | LockPhase::LockedWithoutLocker => !pending,
        LockPhase::Locking | LockPhase::Locked => false,
    }
}

/// The configure size of a lock surface: the output's mode in logical pixels.
pub fn lock_surface_size(mode: (i32, i32), scale: i32) -> (u32, u32) {
    let scale = scale.max(1);
    ((mode.0.max(1) / scale) as u32, (mode.1.max(1) / scale) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_waits_for_a_presented_lock_frame_before_confirming() {
        let (phase, decision) = on_lock_request(LockPhase::Unlocked, false);
        assert_eq!((phase, decision), (LockPhase::Locking, LockDecision::Wait));
        assert_eq!(on_presented(phase, false), (LockPhase::Locking, false), "one output still shows the session");
        assert_eq!(on_presented(phase, true), (LockPhase::Locked, true));
        assert_eq!(on_presented(LockPhase::Locked, true), (LockPhase::Locked, false), "locked is sent once");
    }

    #[test]
    fn blank_outputs_confirm_at_once() {
        assert_eq!(on_lock_request(LockPhase::Unlocked, true), (LockPhase::Locked, LockDecision::ConfirmNow));
    }

    #[test]
    fn a_second_locker_is_refused_while_one_is_alive() {
        assert_eq!(on_lock_request(LockPhase::Locking, false).1, LockDecision::Refuse);
        assert_eq!(on_lock_request(LockPhase::Locked, false).1, LockDecision::Refuse);
    }

    #[test]
    fn a_dead_locker_leaves_the_session_locked_until_a_new_one_locks_and_unlocks() {
        let phase = on_locker_gone(LockPhase::Locked);
        assert_eq!(phase, LockPhase::LockedWithoutLocker);
        assert!(phase.is_locked());
        assert_eq!(on_locker_gone(LockPhase::Locking), LockPhase::LockedWithoutLocker, "dying mid-lock still locks");
        assert_eq!(on_unlock(phase, UnlockSource::OtherLock), phase);
        let (phase, decision) = on_lock_request(phase, false);
        assert_eq!((phase, decision), (LockPhase::Locked, LockDecision::ConfirmNow), "the screen is already blank");
        assert_eq!(on_unlock(phase, UnlockSource::CurrentLocker), LockPhase::Unlocked);
    }

    #[test]
    fn only_the_owning_lock_can_unlock() {
        assert_eq!(unlock_source(true, true, false), UnlockSource::OtherLock, "the held lock outlived the request");
        assert_eq!(unlock_source(true, false, false), UnlockSource::CurrentLocker);
        assert_eq!(unlock_source(false, false, true), UnlockSource::OtherLock, "a killed locker's lock was already dead");
        assert_eq!(
            unlock_source(true, false, true),
            UnlockSource::OtherLock,
            "the locker died in the same batch as another lock's unlock_and_destroy"
        );
        assert_eq!(on_unlock(LockPhase::Locked, UnlockSource::OtherLock), LockPhase::Locked);
        assert_eq!(
            on_unlock(LockPhase::Locking, UnlockSource::CurrentLocker),
            LockPhase::LockedWithoutLocker,
            "unlocking before `locked` is a protocol error that kills the locker"
        );
    }

    #[test]
    fn logind_unlock_always_unlocks() {
        for phase in [LockPhase::Locking, LockPhase::Locked, LockPhase::LockedWithoutLocker] {
            assert_eq!(on_unlock(phase, UnlockSource::Logind), LockPhase::Unlocked);
        }
    }

    #[test]
    fn locked_keys_reach_the_lock_surface_except_vt_switches_and_media_keys() {
        assert_eq!(locked_key(LockPhase::Unlocked, LockedKey::VtSwitch), None);
        assert_eq!(locked_key(LockPhase::Locked, LockedKey::Lock), Some(KeyRoute::Forward), "Super+L goes to the locker");
        assert_eq!(locked_key(LockPhase::Locked, LockedKey::VtSwitch), Some(KeyRoute::VtSwitch));
        assert_eq!(locked_key(LockPhase::Locking, LockedKey::Other), Some(KeyRoute::Forward));
        assert_eq!(locked_key(LockPhase::Locked, LockedKey::Media), Some(KeyRoute::Media));
        assert_eq!(locked_key(LockPhase::LockedWithoutLocker, LockedKey::Media), Some(KeyRoute::Media));
        assert_eq!(locked_key(LockPhase::LockedWithoutLocker, LockedKey::Lock), Some(KeyRoute::SpawnLocker));
        assert_eq!(locked_key(LockPhase::LockedWithoutLocker, LockedKey::Other), Some(KeyRoute::Forward));
        assert_eq!(locked_key(LockPhase::Locked, LockedKey::Power), Some(KeyRoute::Suspend));
        assert_eq!(locked_key(LockPhase::LockedWithoutLocker, LockedKey::Power), Some(KeyRoute::Suspend));
        assert_eq!(locked_key(LockPhase::Unlocked, LockedKey::Power), None);
    }

    #[test]
    fn a_crashed_locker_is_respawned_once() {
        assert!(auto_respawn(false));
        assert!(!auto_respawn(true));
    }

    #[test]
    fn the_locker_is_not_spawned_twice() {
        let now = Instant::now();
        assert!(may_spawn_locker(LockPhase::Unlocked, None, now));
        assert!(!may_spawn_locker(LockPhase::Unlocked, Some(now), now + Duration::from_secs(1)));
        assert!(may_spawn_locker(LockPhase::Unlocked, Some(now), now + SPAWN_GRACE));
        assert!(!may_spawn_locker(LockPhase::Locked, None, now));
        assert!(!may_spawn_locker(LockPhase::Locking, None, now));
        assert!(may_spawn_locker(LockPhase::LockedWithoutLocker, None, now));
    }

    #[test]
    fn lock_surfaces_are_configured_at_the_logical_mode() {
        assert_eq!(lock_surface_size((2560, 1440), 1), (2560, 1440));
        assert_eq!(lock_surface_size((2560, 1440), 2), (1280, 720));
        assert_eq!(lock_surface_size((0, 0), 0), (1, 1));
    }
}
