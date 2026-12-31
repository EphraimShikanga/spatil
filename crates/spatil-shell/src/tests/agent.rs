use super::*;
use AgentEvent::*;
use AgentPhase::*;

#[test]
fn the_prototype_flow_runs_end_to_end() {
    let mut p = Idle;
    for (event, expect) in [(Hold, Listening), (Release, Thinking)] {
        p = transition(p, event, 3).expect("edge exists");
        assert_eq!(p, expect);
    }
    p = WaitingForYou;
    p = transition(p, DoIt, 3).expect("do it");
    assert_eq!(p, Working { step: 0, total: 3 });
    assert_eq!(transition(Answering, Undo, 3), Some(Done));
}

#[test]
fn holding_only_talks_when_nothing_is_in_flight() {
    for p in [Idle, Answering, Done] {
        assert_eq!(transition(p, Hold, 0), Some(Listening), "{p:?}");
    }
    for p in [Thinking, WaitingForYou, Working { step: 1, total: 3 }, Listening] {
        assert_eq!(transition(p, Hold, 0), None, "{p:?}");
    }
}

#[test]
fn escape_cancels_only_listening() {
    assert_eq!(transition(Listening, Cancel, 0), Some(Idle));
    assert_eq!(transition(Thinking, Cancel, 0), None);
    assert_eq!(transition(WaitingForYou, Change, 2), Some(Listening));
    assert_eq!(transition(Thinking, DoIt, 2), None, "nothing executes before the plan");
}

#[test]
fn done_sweeps_then_returns_to_idle() {
    let mut agent = AgentRuntime::default();
    agent.set_phase(Done);
    let first = agent.tick(16.0, 220.0, 22.0);
    assert!(first.park > 0.9, "the sweep starts at twelve: {}", first.park);
    assert_eq!(first.fold, 0.0, "the hands are full length for the sweep");
    let mut last = first.park;
    for _ in 0..80 {
        let look = agent.tick(16.0, 220.0, 22.0);
        assert!(look.park <= last + 1e-6, "the sweep never turns back");
        last = look.park;
    }
    assert_eq!(agent.phase(), Idle, "Done hands over to Idle after 1.2s");
    assert!(last < 0.01, "the hands reached the time: {last}");
}

#[test]
fn the_sweep_curve_is_an_ease_out() {
    assert!(sweep_curve(0.0).abs() < 1e-3);
    assert!((sweep_curve(1.0) - 1.0).abs() < 1e-3);
    assert!(sweep_curve(0.25) > 0.5, "fast start: {}", sweep_curve(0.25));
    let mut prev = 0.0;
    for i in 1..=20 {
        let y = sweep_curve(i as f32 / 20.0);
        assert!(y >= prev - 1e-4);
        prev = y;
    }
}

#[test]
fn thinking_ticks_twelve_discrete_steps_per_six_seconds() {
    let mut agent = AgentRuntime::default();
    agent.script_phase(Thinking);
    let mut angles = Vec::new();
    for _ in 0..360 {
        let look = agent.tick(1000.0 / 60.0, 220.0, 22.0);
        if angles.last() != Some(&look.step_angle) {
            angles.push(look.step_angle);
        }
    }
    assert_eq!(angles.len(), 12, "one jump every 500ms: {angles:?}");
    assert_eq!(angles[0], 0.0, "the bright mark starts at twelve");
}

#[test]
fn marks_carry_the_voice_clockwise_from_twelve() {
    let mut agent = AgentRuntime::default();
    agent.script_phase(Listening);
    agent.set_levels(1.0, 0.0);
    for _ in 0..30 {
        agent.tick(1000.0 / 60.0, 220.0, 22.0);
    }
    agent.set_levels(0.0, 0.0);
    for _ in 0..10 {
        agent.tick(1000.0 / 60.0, 220.0, 22.0);
    }
    let marks = agent.marks();
    assert!(marks[0] < marks[6], "twelve has already gone quiet: {marks:?}");
    assert!(marks.iter().all(|m| (0.0..=1.0).contains(m)));
}

#[test]
fn working_progress_eases_to_each_step() {
    let mut agent = AgentRuntime::default();
    agent.script_phase(Working { step: 1, total: 4 });
    let mut look = AgentLook::default();
    for _ in 0..120 {
        look = agent.tick(1000.0 / 60.0, 220.0, 22.0);
    }
    assert!((look.progress - 0.25).abs() < 0.01, "{}", look.progress);
    assert!(look.arc > 0.99);
}

#[test]
fn holding_the_orb_plays_the_prototype_through_without_an_agent() {
    let mut agent = AgentRuntime::default();
    let frame = 1000.0 / 60.0;
    let run = |agent: &mut AgentRuntime, ms: f32| {
        for _ in 0..(ms / frame) as usize {
            agent.tick(frame, 220.0, 22.0);
        }
    };
    agent.apply(Hold);
    run(&mut agent, 1000.0);
    assert!(agent.transcript.split(' ').count() >= 4, "words arrive: {:?}", agent.transcript);
    agent.apply(Release);
    assert_eq!(agent.phase(), Thinking);
    run(&mut agent, 1600.0);
    assert_eq!(agent.phase(), WaitingForYou, "a plan after 1.5s");
    assert_eq!(agent.plan.len(), 3);
    agent.apply(DoIt);
    run(&mut agent, 1200.0);
    assert_eq!(agent.phase(), Working { step: 1, total: 3 }, "a step every 1.1s");
    run(&mut agent, 2600.0);
    assert_eq!(agent.phase(), Answering, "the answer at 3.7s");
    run(&mut agent, 4600.0);
    assert_eq!(agent.phase(), Done, "the sweep home after 4.5s");
}

#[test]
fn a_scripted_phase_stays_put() {
    let mut agent = AgentRuntime::default();
    agent.script_phase(Thinking);
    for _ in 0..200 {
        agent.tick(16.0, 220.0, 22.0);
    }
    assert_eq!(agent.phase(), Thinking);
}

#[test]
fn without_a_level_the_marks_play_the_vu_keyframes() {
    assert!(vu_level(0, -0.2).abs() < 1e-3, "vu0 starts its cycle at 2.5");
    let peak = (0.8 * 0.9) - 0.2;
    assert!((vu_level(0, peak) - 1.0 / 12.3 * 8.5).abs() < 1e-3, "11 at 80%: {}", vu_level(0, peak));
    let mut agent = AgentRuntime::default();
    agent.script_phase(Listening);
    agent.tick(16.0, 220.0, 22.0);
    let marks = agent.marks();
    assert!(marks.iter().any(|m| (m - marks[0]).abs() > 0.05), "marks differ: {marks:?}");
}

#[test]
fn phases_parse_from_ipc_names() {
    assert_eq!(AgentPhase::parse("Working", &[2.0, 3.0]), Some(Working { step: 2, total: 3 }));
    assert_eq!(AgentPhase::parse("waiting_for_you", &[]), Some(WaitingForYou));
    assert_eq!(AgentPhase::parse("sleeping", &[]), None);
    for p in [Idle, Listening, Thinking, WaitingForYou, Answering, Done] {
        assert_eq!(AgentPhase::parse(p.as_str(), &[]), Some(p));
    }
}
