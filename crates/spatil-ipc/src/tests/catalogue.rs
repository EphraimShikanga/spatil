use super::*;
use crate::msg;

#[test]
fn every_name_is_its_own() {
    let mut names: Vec<&str> = COMMANDS
        .iter()
        .flat_map(|c| std::iter::once(c.name).chain(c.aliases.iter().copied()))
        .collect();
    let all = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all, "a name or alias is listed twice");
}

#[test]
fn every_command_has_a_known_group() {
    for c in COMMANDS {
        assert!(GROUPS.contains(&c.group), "{} is in {:?}", c.name, c.group);
    }
}

#[test]
fn every_example_parses_to_its_command() {
    for c in COMMANDS {
        let parsed = msg::parse_line(c.example).unwrap_or_else(|e| panic!("{}: {e}", c.example));
        assert_eq!(
            command(&parsed.command).map(|d| d.name),
            Some(c.name),
            "{}",
            c.example
        );
        assert_eq!(
            parsed.window_id.is_some(),
            !c.window.is_empty(),
            "{}: window",
            c.example
        );
        assert!(
            c.args.is_empty() <= parsed.args.is_empty(),
            "{}: args it doesn't take",
            c.example
        );
        assert!(
            c.lines.is_empty() <= parsed.lines.is_empty(),
            "{}: lines it doesn't take",
            c.example
        );
    }
}

#[test]
fn a_window_command_takes_its_window_first() {
    for c in COMMANDS
        .iter()
        .filter(|c| !c.window.is_empty() && !c.example.contains("-w"))
    {
        assert!(
            msg::WINDOW_COMMANDS.contains(&c.example.split(' ').next().unwrap()),
            "{}",
            c.name
        );
    }
}
