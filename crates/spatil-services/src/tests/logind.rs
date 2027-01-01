use super::*;

#[test]
fn only_logind_broadcasts_are_believed() {
    let owner = Some(":1.4");
    assert!(accept_signal(Some(":1.4"), None, owner));
    assert!(!accept_signal(Some(":1.99"), None, owner), "another client's forged Unlock");
    assert!(!accept_signal(Some(":1.4"), Some(":1.50"), owner), "a unicast signal is never logind's");
    assert!(!accept_signal(Some(":1.4"), None, None), "no logind, no signals");
    assert!(!accept_signal(None, None, owner));
}

#[test]
fn nested_always_dry_runs_and_the_env_forces_it_on_drm() {
    assert!(dry_run(true, None));
    assert!(dry_run(true, Some("0")), "nested ignores the env");
    assert!(dry_run(false, Some("1")));
    assert!(!dry_run(false, None));
    assert!(!dry_run(false, Some("0")));
    assert!(!dry_run(false, Some("")));
    assert!(!dry_run(false, Some("yes")), "only 1 forces it");
}

#[test]
fn only_yes_and_challenge_enable_an_action() {
    assert!(allowed("yes"));
    assert!(allowed("challenge"));
    for no in ["no", "na", "", "maybe", "Yes"] {
        assert!(!allowed(no), "{no:?}");
    }
}

#[test]
fn gates_follow_each_can_reply() {
    assert_eq!(Gates::from_replies("yes", "challenge", "no", true), Gates { sleep: true, log_out: true, restart: true, shut_down: false });
    assert_eq!(Gates::from_replies("na", "yes", "yes", false), Gates { sleep: false, log_out: false, restart: true, shut_down: true });
    assert_eq!(Gates::default(), Gates { sleep: false, log_out: false, restart: false, shut_down: false });
}

#[test]
fn dry_run_only_logs_every_action() {
    for (action, line) in [
        (Action::Suspend, "dry-run: Suspend"),
        (Action::Reboot, "dry-run: Reboot"),
        (Action::PowerOff, "dry-run: PowerOff"),
        (Action::TerminateSession, "dry-run: TerminateSession"),
        (Action::LockSession, "dry-run: LockSession"),
    ] {
        assert_eq!(plan(action, true, Some("3")), Plan::DryRun(line.to_string()));
        assert_eq!(plan(action, true, None), Plan::DryRun(line.to_string()), "even without a session");
    }
}

#[test]
fn live_actions_call_logind() {
    assert_eq!(plan(Action::Suspend, false, None), Plan::Call(Call::Power("Suspend")));
    assert_eq!(plan(Action::Reboot, false, Some("3")), Plan::Call(Call::Power("Reboot")));
    assert_eq!(plan(Action::PowerOff, false, Some("3")), Plan::Call(Call::Power("PowerOff")));
    assert_eq!(plan(Action::TerminateSession, false, Some("3")), Plan::Call(Call::Session("TerminateSession", "3".into())));
    assert_eq!(plan(Action::LockSession, false, Some("c2")), Plan::Call(Call::Session("LockSession", "c2".into())));
    assert_eq!(plan(Action::TerminateSession, false, None), Plan::NoSession);
}

#[test]
fn the_dry_run_log_records_without_a_bus() {
    let mut log = DryRunLog::new(true);
    assert!(log.intercept(Action::Suspend));
    assert!(log.intercept(Action::TerminateSession), "log out only logs; Spatil keeps running");
    assert!(log.intercept(Action::PowerOff));
    assert_eq!(log.actions, vec!["Suspend", "TerminateSession", "PowerOff"]);
    let mut live = DryRunLog::new(false);
    assert!(!live.intercept(Action::Reboot), "a live action goes on to the worker");
    assert!(live.actions.is_empty());
}

#[test]
fn a_dry_run_keep_awake_reads_as_asked() {
    assert!(keep_awake_reading(true, true, false), "the toggle must not turn itself off");
    assert!(!keep_awake_reading(true, false, false));
    assert!(!keep_awake_reading(false, true, false), "live: only a held fd reads on");
    assert!(keep_awake_reading(false, true, true));
}

#[test]
fn failures_read_as_notes() {
    let auth = Some("org.freedesktop.DBus.Error.InteractiveAuthorizationRequired");
    assert_eq!(failure_note(Action::Reboot, auth), "Couldn't restart: permission required");
    assert_eq!(failure_note(Action::PowerOff, Some("org.freedesktop.DBus.Error.AccessDenied")), "Couldn't shut down: permission required");
    assert_eq!(failure_note(Action::Suspend, Some("org.freedesktop.login1.OperationInProgress")), "Couldn't sleep: already in progress");
    assert_eq!(failure_note(Action::TerminateSession, None), "Couldn't log out");
    assert_eq!(failure_note(Action::LockSession, Some("org.example.Other")), "Couldn't lock");
}

#[test]
fn the_locked_hint_is_skipped_under_dry_run() {
    let session = Session { id: "3".into(), path: "/org/freedesktop/login1/session/_33".into() };
    assert_eq!(locked_hint_target(false, Some(&session)), Some("/org/freedesktop/login1/session/_33"));
    assert_eq!(locked_hint_target(true, Some(&session)), None);
    assert_eq!(locked_hint_target(false, None), None);
}

#[test]
fn keep_awake_takes_and_releases_once() {
    let k = Inhibitor::KeepAwake;
    assert_eq!(inhibit_step(k, true, false, false), Step::Take);
    assert_eq!(inhibit_step(k, true, true, false), Step::Nothing);
    assert_eq!(inhibit_step(k, false, true, false), Step::Release);
    assert_eq!(inhibit_step(k, false, false, false), Step::Nothing);
}

#[test]
fn dry_run_never_takes_an_inhibitor() {
    assert_eq!(inhibit_step(Inhibitor::KeepAwake, true, false, true), Step::DryRun("dry-run: Inhibit idle:sleep".into()));
    assert_eq!(inhibit_step(Inhibitor::SleepDelay, true, false, true), Step::DryRun("dry-run: Inhibit sleep delay".into()));
    assert_eq!(inhibit_step(Inhibitor::KeepAwake, false, false, true), Step::Nothing);
    for want in [true, false] {
        assert_ne!(inhibit_step(Inhibitor::KeepAwake, want, false, true), Step::Take);
    }
}

#[test]
fn a_borrowed_power_button_takes_only_the_power_key_inhibitor_for_real() {
    assert!(!inhibit_dry_run(Inhibitor::PowerKey, true, true));
    assert!(inhibit_dry_run(Inhibitor::PowerKey, true, false));
    assert!(inhibit_dry_run(Inhibitor::KeepAwake, true, true), "keep awake still dry-runs");
    assert!(inhibit_dry_run(Inhibitor::SleepDelay, true, true));
    assert!(!inhibit_dry_run(Inhibitor::KeepAwake, false, false), "DRM is never dry-run");
}

#[test]
fn the_inhibitors_are_as_specified() {
    assert_eq!(Inhibitor::KeepAwake.args(), ("idle:sleep", "Spatil", "Keep awake", "block"));
    assert_eq!(Inhibitor::SleepDelay.args().3, "delay");
    let (what, _, _, mode) = Inhibitor::PowerKey.args();
    assert_eq!((what, mode), ("handle-power-key", "block"));
    assert_eq!(
        inhibit_step(Inhibitor::PowerKey, true, false, true),
        Step::DryRun("dry-run: Inhibit handle-power-key".into())
    );
}

#[test]
fn the_lid_inhibitor_blocks_the_lid_switch_and_is_never_taken_nested() {
    let (what, _, _, mode) = Inhibitor::LidSwitch.args();
    assert_eq!((what, mode), ("handle-lid-switch", "block"));
    assert!(inhibit_dry_run(Inhibitor::LidSwitch, true, true), "even with the power button borrowed");
    assert!(!inhibit_dry_run(Inhibitor::LidSwitch, false, false));
    assert_eq!(
        inhibit_step(Inhibitor::LidSwitch, true, false, true),
        Step::DryRun("dry-run: Inhibit handle-lid-switch".into())
    );
}

#[test]
fn the_session_is_looked_up_by_id_then_pid_then_auto() {
    assert_eq!(lookups(Some("3"), 42), vec![Lookup::ById("3".into()), Lookup::ByPid(42), Lookup::Auto]);
    assert_eq!(lookups(None, 42), vec![Lookup::ByPid(42), Lookup::Auto]);
    assert_eq!(lookups(Some(""), 42), vec![Lookup::ByPid(42), Lookup::Auto]);
}

#[test]
fn only_who_would_make_logind_refuse_holds_a_shutdown_back() {
    let entry = |what: &str, who: &str, mode: &str, uid: u32| (what.to_string(), who.to_string(), "Installing updates".to_string(), mode.to_string(), uid, 7);
    let listed = vec![
        entry("shutdown:sleep", "PackageKit", "block", 0),
        entry("shutdown", "Waits a little", "delay", 0),
        entry("sleep:handle-power-key", "Spatil", "block", 1000),
        entry("shutdown", "My own", "block-weak", 1000),
        entry("idle:shutdown", "Somebody's", "block-weak", 0),
    ];
    let who: Vec<String> = holds(listed, 1000).into_iter().map(|hold| hold.who).collect();
    assert_eq!(who, ["PackageKit", "Somebody's"]);
}

#[test]
fn insisting_goes_past_what_holds_it_back_and_never_past_a_dry_run() {
    assert_eq!(plan_anyway(Action::PowerOff, false, None), Plan::Call(Call::PowerAnyway("PowerOffWithFlags")));
    assert_eq!(plan_anyway(Action::Reboot, false, None), Plan::Call(Call::PowerAnyway("RebootWithFlags")));
    assert_eq!(plan_anyway(Action::TerminateSession, false, Some("3")), plan(Action::TerminateSession, false, Some("3")));
    for action in [Action::PowerOff, Action::Reboot, Action::TerminateSession] {
        assert_eq!(plan_anyway(action, true, Some("3")), Plan::DryRun(format!("dry-run: {}", action.method())));
    }
}
