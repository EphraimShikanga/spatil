use super::*;

fn json(line: &str) -> serde_json::Value {
    serde_json::to_value(parse_line(line).unwrap()).unwrap()
}

#[test]
fn a_window_command_takes_its_window_then_its_numbers() {
    let cmd = parse_line("spatil msg move 2 0.5 0 -1").unwrap();
    assert_eq!((cmd.command.as_str(), cmd.window_id, cmd.args.as_slice(), cmd.text), ("move", Some(2), &[0.5, 0.0, -1.0][..], None));
    assert_eq!(parse_line("move -w 3 1 2 3").unwrap().window_id, Some(3), "-w names it explicitly");
    assert_eq!(parse_line("close 4").unwrap().window_id, Some(4));
}

#[test]
fn the_prefix_is_optional_and_other_words_become_text() {
    assert_eq!(json("action set_scene aether"), json("spatil msg action set_scene aether"));
    let cmd = parse_line("action set_scene aether").unwrap();
    assert_eq!(cmd.text.as_deref(), Some("set_scene aether"));
    assert_eq!(cmd.window_id, None, "only window commands take a window");
    let rain = parse_line("world set rain 0.6").unwrap();
    assert_eq!((rain.text.as_deref(), rain.args.as_slice()), (Some("set rain"), &[0.6][..]));
    assert_eq!(parse_line("lid 1").unwrap().args, vec![1.0], "a number is an arg when no window is taken");
}

#[test]
fn quotes_group_and_lines_collect() {
    let cmd = parse_line(r#"familiar_notification "Build done: 3 tests" "#).unwrap();
    assert_eq!(cmd.text.as_deref(), Some("Build done: 3 tests"));
    assert!(cmd.args.is_empty(), "a number inside quotes stays text");
    let plan = parse_line("agent_plan --line 'open the terminal' --line \"run \\\"cargo\\\"\"").unwrap();
    assert_eq!(plan.lines, vec!["open the terminal", "run \"cargo\""]);
}

#[test]
fn it_is_the_wire_format() {
    assert_eq!(json("move 2 0.5 0 -1"), serde_json::json!({ "command": "move", "window_id": 2, "args": [0.5, 0.0, -1.0], "text": null, "lines": [] }));
    let back: SpatilCommand = serde_json::from_value(json("scene_state")).unwrap();
    assert_eq!(back.command, "scene_state");
}

#[test]
fn mistakes_are_errors() {
    for bad in ["", "spatil", "spatil run move", "Move 1", "move -w", "move -w x", "agent_plan --line", "say 'hello"] {
        assert!(parse_line(bad).is_err(), "{bad:?}");
    }
}
