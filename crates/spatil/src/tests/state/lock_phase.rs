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

fn started(secs: u64, running: bool) -> Option<Starting> {
    Some(Starting { waited: Duration::from_secs(secs), running })
}

#[test]
fn the_locker_is_not_spawned_twice() {
    for phase in [LockPhase::Unlocked, LockPhase::Covered, LockPhase::LockedWithoutLocker] {
        assert!(may_spawn_locker(phase, None));
        assert!(!may_spawn_locker(phase, started(1, true)));
        assert!(!may_spawn_locker(phase, started(9, true)), "still running and not yet locked");
        assert!(!may_spawn_locker(phase, started(60, true)), "a stuck one is ended first");
        assert!(!may_spawn_locker(phase, started(1, false)), "it may have gone on in the background");
        assert!(may_spawn_locker(phase, started(3, false)));
    }
    for phase in [LockPhase::Locking, LockPhase::Locked] {
        assert!(!may_spawn_locker(phase, None));
        assert!(!may_spawn_locker(phase, started(3, false)));
    }
}

#[test]
fn a_locker_that_hangs_is_stuck_and_one_that_exits_has_failed() {
    let outcome = |secs, running| started(secs, running).unwrap().outcome();
    assert_eq!(outcome(9, true), Outcome::Waiting);
    assert_eq!(outcome(10, true), Outcome::Stuck);
    assert_eq!(outcome(2, false), Outcome::Waiting);
    assert_eq!(outcome(3, false), Outcome::Failed);
}

#[test]
fn a_cover_hides_everything_but_is_no_lock() {
    assert!(LockPhase::Covered.is_locked(), "nothing is drawn and nobody hears input");
    assert!(!LockPhase::Covered.is_held());
    assert_eq!(on_lock_request(LockPhase::Covered, false), (LockPhase::Locking, LockDecision::Wait));
    assert_eq!(on_lock_request(LockPhase::Covered, true), (LockPhase::Locked, LockDecision::ConfirmNow));
    assert_eq!(on_presented(LockPhase::Covered, true), (LockPhase::Covered, false), "a covered frame confirms nothing");
    assert_eq!(on_locker_gone(LockPhase::Covered), LockPhase::Covered);
    assert_eq!(on_unlock(LockPhase::Covered, UnlockSource::OtherLock), LockPhase::Covered);
    assert_eq!(locked_key(LockPhase::Covered, LockedKey::VtSwitch), Some(KeyRoute::VtSwitch));
}

#[test]
fn lock_surfaces_are_configured_at_the_logical_mode() {
    assert_eq!(lock_surface_size((2560, 1440), 1.0), (2560, 1440));
    assert_eq!(lock_surface_size((2560, 1440), 2.0), (1280, 720));
    assert_eq!(lock_surface_size((1920, 1080), 1.25), (1536, 864));
    assert_eq!(lock_surface_size((0, 0), 0.0), (1, 1));
}
