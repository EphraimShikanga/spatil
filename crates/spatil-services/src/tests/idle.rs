use super::*;

fn plan() -> Plan {
    Plan { dim: 270, lock: 300, screen_off: 330, suspend_ac: 0, suspend_battery: 900, locked_screen_off: 30 }
}

fn at(idle_s: f64) -> Facts {
    Facts { idle_s, ..Facts::default() }
}

fn run(machine: &mut Machine, plan: &Plan, facts: Facts) -> Vec<Act> {
    machine.tick(plan, &facts)
}

#[test]
fn the_stages_run_in_order_each_once() {
    let mut m = Machine::default();
    let p = plan();
    assert_eq!(run(&mut m, &p, at(100.0)), vec![]);
    assert_eq!(run(&mut m, &p, at(270.0)), vec![Act::IdleHint(true), Act::Dim]);
    assert_eq!(run(&mut m, &p, at(280.0)), vec![]);
    assert_eq!(run(&mut m, &p, at(300.0)), vec![Act::Lock]);
    assert_eq!(run(&mut m, &p, Facts { locked: true, locked_for_s: 1.0, ..at(330.0) }), vec![Act::ScreenOff]);
    assert_eq!(run(&mut m, &p, Facts { locked: true, ..at(5000.0) }), vec![], "suspend is never on AC by default");
    assert_eq!(m.stage(), Some(Stage::ScreenOff));
}

#[test]
fn a_late_tick_runs_everything_due_in_order() {
    let mut m = Machine::default();
    let acts = run(&mut m, &plan(), Facts { on_battery: true, ..at(1000.0) });
    assert_eq!(acts, vec![Act::IdleHint(true), Act::Dim, Act::Lock, Act::ScreenOff, Act::Suspend]);
}

#[test]
fn zero_skips_a_stage() {
    let p = Plan { dim: 0, lock: 0, ..plan() };
    let mut m = Machine::default();
    assert_eq!(run(&mut m, &p, at(300.0)), vec![]);
    assert_eq!(run(&mut m, &p, at(330.0)), vec![Act::IdleHint(true), Act::ScreenOff]);
    let none = Plan::default();
    assert_eq!(Machine::default().tick(&none, &at(1e6)), vec![]);
}

#[test]
fn a_stage_set_sooner_than_the_one_before_runs_right_after_it() {
    let p = Plan { dim: 400, lock: 300, ..plan() };
    assert_eq!(p.times(false), [Some(400.0), Some(400.0), Some(400.0), None]);
    let mut m = Machine::default();
    assert_eq!(run(&mut m, &p, at(350.0)), vec![]);
    assert_eq!(run(&mut m, &p, at(400.0)), vec![Act::IdleHint(true), Act::Dim, Act::Lock, Act::ScreenOff]);
}

#[test]
fn input_cancels_what_is_left_and_undoes_the_reversible() {
    let mut m = Machine::default();
    let p = plan();
    run(&mut m, &p, at(270.0));
    assert_eq!(m.input(), vec![Act::Undim { restore: true }, Act::IdleHint(false)]);
    assert_eq!(m.stage(), None);
    assert_eq!(run(&mut m, &p, at(10.0)), vec![], "the clock starts again");

    run(&mut m, &p, at(331.0));
    assert_eq!(m.input(), vec![Act::Undim { restore: true }, Act::ScreenOn, Act::IdleHint(false)]);
    assert_eq!(m.input(), vec![], "a second input has nothing left to undo");
}

#[test]
fn a_brightness_change_while_dimmed_is_kept() {
    let mut m = Machine::default();
    m.brightness_changed();
    run(&mut m, &plan(), at(270.0));
    assert_eq!(m.input(), vec![Act::Undim { restore: true }, Act::IdleHint(false)], "a change before the dim doesn't count");
    run(&mut m, &plan(), at(270.0));
    m.brightness_changed();
    assert_eq!(m.input(), vec![Act::Undim { restore: false }, Act::IdleHint(false)]);
}

#[test]
fn locked_there_is_no_dim_and_the_screen_goes_off_after_its_own_wait() {
    let mut m = Machine::default();
    let p = plan();
    let locked = |idle_s, locked_for_s| Facts { locked: true, locked_for_s, ..at(idle_s) };
    assert_eq!(run(&mut m, &p, locked(29.0, 29.0)), vec![]);
    assert_eq!(run(&mut m, &p, locked(30.0, 30.0)), vec![Act::IdleHint(true), Act::ScreenOff]);

    // Locked by the lock stage at 300 s: off 30 s after the lock came up.
    let mut m = Machine::default();
    run(&mut m, &p, at(270.0));
    run(&mut m, &p, at(300.0));
    let p = Plan { screen_off: 0, ..p };
    assert_eq!(run(&mut m, &p, locked(310.0, 10.0)), vec![]);
    assert_eq!(run(&mut m, &p, locked(330.0, 30.0)), vec![Act::ScreenOff]);
}

#[test]
fn locked_by_hand_skips_the_lock_stage() {
    let mut m = Machine::default();
    let p = Plan { locked_screen_off: 0, ..plan() };
    let locked = Facts { locked: true, locked_for_s: 400.0, ..at(300.0) };
    assert_eq!(run(&mut m, &p, locked), vec![], "no dim and no second lock");
    assert!(m.has(Stage::Lock));
}

#[test]
fn keep_awake_holds_the_locked_screen_on() {
    let mut m = Machine::default();
    let held = Facts { locked: true, locked_for_s: 100.0, keep_awake: true, held: true, ..at(100.0) };
    assert_eq!(run(&mut m, &plan(), held), vec![]);
}

#[test]
fn a_hold_runs_nothing_and_lifts_the_dim() {
    let mut m = Machine::default();
    let p = plan();
    assert_eq!(run(&mut m, &p, Facts { held: true, ..at(1000.0) }), vec![]);
    run(&mut m, &p, at(270.0));
    assert_eq!(run(&mut m, &p, Facts { held: true, ..at(290.0) }), vec![Act::Undim { restore: true }, Act::IdleHint(false)]);
    assert_eq!(m.stage(), None);
}

#[test]
fn battery_and_ac_suspend_differently() {
    let p = Plan { suspend_ac: 1200, ..plan() };
    let mut m = Machine::default();
    run(&mut m, &p, Facts { locked: true, locked_for_s: 600.0, ..at(899.0) });
    assert!(!m.has(Stage::Suspend));
    assert_eq!(run(&mut m, &p, Facts { on_battery: true, locked: true, locked_for_s: 600.0, ..at(900.0) }), vec![Act::Suspend]);

    let mut m = Machine::default();
    run(&mut m, &p, Facts { locked: true, locked_for_s: 900.0, ..at(1100.0) });
    assert!(!m.has(Stage::Suspend), "on AC it waits for suspend_after");
    assert_eq!(run(&mut m, &p, Facts { locked: true, locked_for_s: 1000.0, ..at(1200.0) }), vec![Act::Suspend]);
}

#[test]
fn the_countdown_leads_to_the_next_stage_that_runs() {
    let mut m = Machine::default();
    let p = plan();
    run(&mut m, &p, at(270.0));
    let c = m.countdown(&p, &at(272.0)).expect("a countdown");
    assert_eq!(c.next, Stage::Lock);
    assert_eq!(c.length_s, 30.0);
    assert_eq!(c.left_s.ceil(), 28.0);
    assert!((c.level() - 28.0 / 30.0).abs() < 1e-6);

    let no_lock = Plan { lock: 0, ..p };
    assert_eq!(m.countdown(&no_lock, &at(318.0)).map(|c| (c.next, c.left_s.ceil())), Some((Stage::ScreenOff, 12.0)));
    let only_sleep = Plan { lock: 0, screen_off: 0, ..p };
    assert_eq!(m.countdown(&only_sleep, &Facts { on_battery: true, ..at(300.0) }).map(|c| c.next), Some(Stage::Suspend));
    assert_eq!(m.countdown(&only_sleep, &at(300.0)), None, "on AC nothing follows the dim");
}

#[test]
fn no_countdown_before_the_dim_or_after_the_next_stage() {
    let mut m = Machine::default();
    let p = plan();
    assert_eq!(m.countdown(&p, &at(100.0)), None);
    run(&mut m, &p, at(270.0));
    run(&mut m, &p, at(300.0));
    assert_eq!(m.countdown(&p, &at(301.0)), None);
}

#[test]
fn the_dial_level_runs_down_to_zero() {
    let c = |left_s| Countdown { next: Stage::Lock, left_s, length_s: 30.0 };
    assert_eq!(c(30.0).level(), 1.0);
    assert_eq!(c(15.0).level(), 0.5);
    assert_eq!(c(0.0).level(), 0.0);
}


#[test]
fn next_names_the_coming_stage_and_when() {
    let m = Machine::default();
    assert_eq!(m.next(&plan(), &at(10.0)), Some((Stage::Dim, 270.0)));
    assert_eq!(m.next(&plan(), &Facts { held: true, ..at(10.0) }), None);
    let locked = Facts { locked: true, locked_for_s: 5.0, ..at(100.0) };
    assert_eq!(m.next(&plan(), &locked), Some((Stage::Lock, 300.0)));
}

fn away(idle_s: f64) -> Facts {
    Facts { in_background: true, on_battery: true, ..at(idle_s) }
}

#[test]
fn in_the_background_it_locks_once_and_leaves_the_computer_alone() {
    let mut m = Machine::default();
    let p = Plan { suspend_ac: 900, ..plan() };
    assert_eq!(m.next(&p, &away(10.0)), Some((Stage::Lock, 300.0)));
    assert_eq!(run(&mut m, &p, away(270.0)), vec![Act::IdleHint(true)], "logind can tell, and nothing dims");
    assert_eq!(m.stage(), None);
    assert!(!m.at_rest(), "input still has that to take back");
    assert_eq!(run(&mut m, &p, away(300.0)), vec![Act::Lock]);
    assert_eq!(m.next(&p, &away(301.0)), None);
    for s in [300.0, 330.0, 900.0, 1e6] {
        let locked = Facts { locked: true, locked_for_s: s, ..away(s) };
        assert_eq!(run(&mut m, &p, locked), vec![], "no screen off and no suspend after {s}s");
        assert_eq!(run(&mut m, &p, away(s)), vec![], "and no second lock, were it still unlocked");
    }
    assert_eq!(m.stage(), Some(Stage::Lock));
}

#[test]
fn already_locked_in_the_background_only_tells_logind() {
    let mut m = Machine::default();
    let locked = Facts { locked: true, locked_for_s: 5000.0, ..away(5000.0) };
    assert_eq!(m.next(&plan(), &locked), None);
    assert_eq!(run(&mut m, &plan(), locked), vec![Act::IdleHint(true)]);
    assert_eq!(run(&mut m, &plan(), locked), vec![]);
}

#[test]
fn a_hold_in_the_background_runs_nothing_and_touches_nothing() {
    let mut m = Machine::default();
    run(&mut m, &plan(), at(270.0));
    assert!(m.has(Stage::Dim), "dimmed before you left");
    assert_eq!(run(&mut m, &plan(), Facts { held: true, ..away(5000.0) }), vec![], "the brightness is not ours now");
}

#[test]
fn a_dim_or_a_screen_off_from_before_waits_until_you_are_back() {
    for (left_at, undone) in [
        (270.0, vec![Act::Undim { restore: true }, Act::IdleHint(false)]),
        (300.0, vec![Act::Undim { restore: true }, Act::IdleHint(false)]),
        (330.0, vec![Act::Undim { restore: true }, Act::ScreenOn, Act::IdleHint(false)]),
        (900.0, vec![Act::Undim { restore: true }, Act::ScreenOn, Act::IdleHint(false)]),
    ] {
        let mut m = Machine::default();
        let p = plan();
        run(&mut m, &p, Facts { on_battery: true, ..at(left_at) });
        assert_eq!(m.countdown(&p, &away(left_at + 1.0)), None, "nothing is coming that a countdown could show");
        run(&mut m, &p, away(left_at + 400.0));
        assert_eq!(m.input(), undone, "left at {left_at}s");
        assert_eq!(m, Machine::default());
        assert_eq!(run(&mut m, &p, at(10.0)), vec![], "the stages start again from zero");
        assert_eq!(run(&mut m, &p, at(270.0)), vec![Act::IdleHint(true), Act::Dim]);
    }
}

#[test]
fn waking_in_the_background_lets_it_lock_again_and_leaves_the_screen_alone() {
    let mut m = Machine::default();
    let p = plan();
    run(&mut m, &p, at(330.0));
    assert_eq!(m.input_in_background(), vec![Act::IdleHint(false)]);
    assert_eq!(run(&mut m, &p, away(300.0)), vec![Act::IdleHint(true), Act::Lock]);
    assert_eq!(m.input(), vec![Act::Undim { restore: true }, Act::ScreenOn, Act::IdleHint(false)]);
}
