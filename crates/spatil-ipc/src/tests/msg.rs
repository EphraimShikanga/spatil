use super::*;

fn json(line: &str) -> serde_json::Value {
    serde_json::to_value(parse_line(line).unwrap()).unwrap()
}

#[test]
fn a_window_command_takes_its_window_then_its_numbers() {
    let cmd = parse_line("spatil msg move 2 0.5 0 -1").unwrap();
    assert_eq!(
        (
            cmd.command.as_str(),
            cmd.window_id,
            cmd.args.as_slice(),
            cmd.text
        ),
        ("move", Some(2), &[0.5, 0.0, -1.0][..], None)
    );
    assert_eq!(
        parse_line("move -w 3 1 2 3").unwrap().window_id,
        Some(3),
        "-w names it explicitly"
    );
    assert_eq!(parse_line("close 4").unwrap().window_id, Some(4));
}

#[test]
fn the_prefix_is_optional_and_other_words_become_text() {
    assert_eq!(
        json("action set_scene aether"),
        json("spatil msg action set_scene aether")
    );
    let cmd = parse_line("action set_scene aether").unwrap();
    assert_eq!(cmd.text.as_deref(), Some("set_scene aether"));
    assert_eq!(cmd.window_id, None, "only window commands take a window");
    let rain = parse_line("world set rain 0.6").unwrap();
    assert_eq!(
        (rain.text.as_deref(), rain.args.as_slice()),
        (Some("set rain"), &[0.6][..])
    );
    assert_eq!(
        parse_line("lid 1").unwrap().args,
        vec![1.0],
        "a number is an arg when no window is taken"
    );
}

#[test]
fn quotes_group_and_lines_collect() {
    let cmd = parse_line(r#"familiar_notification "Build done: 3 tests" "#).unwrap();
    assert_eq!(cmd.text.as_deref(), Some("Build done: 3 tests"));
    assert!(cmd.args.is_empty(), "a number inside quotes stays text");
    let plan =
        parse_line("agent_plan --line 'open the terminal' --line \"run \\\"cargo\\\"\"").unwrap();
    assert_eq!(plan.lines, vec!["open the terminal", "run \"cargo\""]);
}

#[test]
fn it_is_the_wire_format() {
    assert_eq!(
        json("move 2 0.5 0 -1"),
        serde_json::json!({ "command": "move", "window_id": 2, "args": [0.5, 0.0, -1.0], "text": null, "lines": [] })
    );
    let back: SpatilCommand = serde_json::from_value(json("scene_state")).unwrap();
    assert_eq!(back.command, "scene_state");
}

#[test]
fn mistakes_are_errors() {
    for bad in [
        "",
        "spatil",
        "spatil run move",
        "Move 1",
        "move -w",
        "move -w x",
        "agent_plan --line",
        "say 'hello",
    ] {
        assert!(parse_line(bad).is_err(), "{bad:?}");
    }
}

#[cfg(unix)]
mod over_a_socket {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::time::Duration;

    use super::super::send_to;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(String::from).collect()
    }

    /// A socket in a fresh folder that answers each line with `answer(line)`.
    fn spatil(name: &str, answer: fn(&str) -> Vec<String>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("spatil-msg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("spatil.sock");
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).unwrap();
            for out in answer(&line) {
                writer.write_all(out.as_bytes()).unwrap();
            }
            std::thread::sleep(Duration::from_millis(300));
        });
        path
    }

    #[test]
    fn a_state_command_waits_past_other_events_for_its_own() {
        let path = spatil("state", |line| {
            assert!(line.contains("\"command\":\"scene_state\""), "{line}");
            vec![
                "{\"event\":\"window_committed\",\"window_id\":4}\n".into(),
                "{\"event\":\"scene_state\",\"data\":{\"windows\":[]}}\n".into(),
            ]
        });
        let event = send_to(&path, &words("scene_state"), Duration::from_secs(2))
            .unwrap()
            .unwrap();
        assert_eq!(event.event, "scene_state");
    }

    #[test]
    fn a_command_with_no_answer_returns_once_sent() {
        let path = spatil("plain", |line| {
            assert!(
                line.contains("\"window_id\":3") && line.contains("[0.0,1.5,-2.0]"),
                "{line}"
            );
            vec![]
        });
        assert!(
            send_to(&path, &words("move 3 0 1.5 -2"), Duration::from_secs(2))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_unknown_command_never_reaches_the_socket() {
        let err = send_to(
            std::path::Path::new("/nonexistent/spatil.sock"),
            &words("fly_away"),
            Duration::from_secs(1),
        )
        .unwrap_err();
        assert!(err.contains("not a command"), "{err}");
    }
}

#[test]
fn an_old_name_says_what_it_is_called_now() {
    for (old, now) in [("village 2", "workspace"), ("rename_village Work 2", "rename_workspace")] {
        assert!(parse_line(old).unwrap_err().contains(&format!("\"{now}\"")), "{old}");
    }
}
