use spatil_ipc::catalogue::{COMMANDS, EVENTS};

/// Every quoted name in a match arm of `apply_ipc_command`, before the catch-all.
fn handled() -> Vec<String> {
    let source = include_str!("../../ipc/commands.rs");
    let body = &source[source.find("match cmd.command.as_str()").unwrap()..source.find("other => tracing::warn!").unwrap()];
    body.lines()
        .map(str::trim)
        .filter(|l| l.starts_with('"') && l.contains("=>"))
        .flat_map(|l| l[..l.find("=>").unwrap()].split('|').map(|n| n.trim().trim_matches('"').to_string()).collect::<Vec<_>>())
        // The one that is answered to who asked, before the others are looked at.
        .chain(include_str!("../../ipc.rs").contains("cmd.command == \"pick_share\"").then(|| "pick_share".to_string()))
        .collect()
}

/// The names of events sent with `SpatilEvent::new` or `with_data` in `source`.
fn sent(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for marker in ["SpatilEvent::new(\"", "SpatilEvent::with_data(\""] {
        for (at, _) in source.match_indices(marker) {
            let rest = &source[at + marker.len()..];
            out.push(rest[..rest.find('"').unwrap()].to_string());
        }
    }
    out
}

#[test]
fn the_catalogue_lists_exactly_what_the_socket_handles() {
    let mut handled = handled();
    let mut listed: Vec<String> = COMMANDS
        .iter()
        .flat_map(|c| std::iter::once(c.name).chain(c.aliases.iter().copied()))
        .map(String::from)
        .collect();
    handled.sort();
    listed.sort();
    assert!(handled.len() > 30, "the dispatch wasn't read: {handled:?}");
    assert_eq!(handled, listed);
}

#[test]
fn every_event_sent_is_a_reply_or_listed() {
    let sources = [
        include_str!("../../ipc/commands.rs"),
        include_str!("../../handlers/compositor.rs"),
        include_str!("../../handlers/xdg_shell.rs"),
        include_str!("../../input/switches.rs"),
        include_str!("../../familiar/idle.rs"),
        include_str!("../../familiar/output_power.rs"),
        include_str!("../../capture/recording.rs"),
    ];
    for name in sources.iter().flat_map(|s| sent(s)) {
        let replied = COMMANDS.iter().any(|c| c.reply == Some(&name));
        let listed = EVENTS.iter().any(|e| e.name == name);
        assert!(replied || listed, "{name} is sent but neither a reply nor a listed event");
    }
    for e in EVENTS {
        assert!(sources.iter().any(|s| sent(s).contains(&e.name.to_string())), "{} is listed but never sent", e.name);
    }
}

#[test]
fn a_capture_answers_with_its_own_name() {
    for kind in [crate::capture::Kind::Screenshot, crate::capture::Kind::BugBundle] {
        let c = spatil_ipc::catalogue::command(kind.command()).unwrap();
        assert_eq!(c.reply, Some(kind.command()));
    }
}
