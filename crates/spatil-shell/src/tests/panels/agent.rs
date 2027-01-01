use super::*;

#[test]
fn plan_steps_read_as_one_line_each() {
    let demo = crate::sample::Demo::design();
    assert_eq!(inline_text(&demo.plan[1]), "Push Research two layers back");
    let runs = plan_runs(&demo.plan[0], 0);
    assert_eq!(runs.iter().filter(|r| r.tag.is_some()).count(), 2, "kitty and Firefox are tags");
    assert_eq!(runs.last().unwrap().weight, 500, "Research is medium");
}

#[test]
fn run_steps_take_their_states_style() {
    let demo = crate::sample::Demo::design();
    let done = run_runs(&demo.run[0], 0, Step::Done);
    assert_eq!(done[0].color, Tone::Quiet.rgba());
    assert_eq!(done[1].color, Tone::Text.rgba(), "the name stays lit");
    let pending = run_runs(&demo.run[2], 2, Step::Pending);
    assert!(pending.iter().all(|r| r.color == Tone::Later.rgba()));
}
