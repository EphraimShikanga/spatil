//! The confirm row's running-command check: a terminal's foreground job that is not a shell.

use std::collections::HashMap;
use std::path::Path;

const SHELLS: [&str; 6] = ["bash", "zsh", "fish", "sh", "nu", "dash"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    pub pid: u32,
    pub comm: String,
    pub ppid: u32,
    pub pgrp: i32,
    pub tty_nr: i32,
    pub tpgid: i32,
}

/// One `/proc/<pid>/stat` line; comm may hold spaces and parentheses, so split at the last ')'.
pub fn parse_stat(line: &str) -> Option<Stat> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    let pid = line[..open].trim().parse().ok()?;
    let comm = line.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = line.get(close + 1..)?.split_whitespace().collect();
    // rest[0] is the state; then ppid, pgrp, session, tty_nr, tpgid.
    Some(Stat {
        pid,
        comm,
        ppid: rest.get(1)?.parse().ok()?,
        pgrp: rest.get(2)?.parse().ok()?,
        tty_nr: rest.get(4)?.parse().ok()?,
        tpgid: rest.get(5)?.parse().ok()?,
    })
}

pub fn read_table(proc_root: &Path) -> HashMap<u32, Stat> {
    let Ok(dir) = std::fs::read_dir(proc_root) else { return HashMap::new() };
    dir.filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())))
        .filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok())
        .filter_map(|line| parse_stat(&line))
        .map(|s| (s.pid, s))
        .collect()
}

fn is_shell(comm: &str) -> bool {
    SHELLS.contains(&comm)
}

/// A descendant on a terminal other than the client's own, in that terminal's foreground
/// group, that is not a shell. The other-terminal rule keeps an app started from a terminal
/// (whose children share that terminal's foreground group) from counting.
pub fn has_running_command(table: &HashMap<u32, Stat>, client: u32) -> bool {
    let Some(root) = table.get(&client) else { return false };
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for s in table.values() {
        children.entry(s.ppid).or_default().push(s.pid);
    }
    let mut stack = children.get(&client).cloned().unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    while let Some(pid) = stack.pop() {
        if !seen.insert(pid) {
            continue;
        }
        let Some(s) = table.get(&pid) else { continue };
        let foreground = s.tty_nr != 0 && s.tty_nr != root.tty_nr && s.tpgid > 0 && s.pgrp == s.tpgid;
        if foreground && !is_shell(&s.comm) {
            return true;
        }
        stack.extend(children.get(&pid).into_iter().flatten().copied());
    }
    false
}

/// The client pids (in the given order, without repeats) that have a running command.
pub fn running(proc_root: &Path, clients: &[u32]) -> Vec<u32> {
    let table = read_table(proc_root);
    let mut out = Vec::new();
    for &pid in clients {
        if !out.contains(&pid) && has_running_command(&table, pid) {
            out.push(pid);
        }
    }
    out
}

/// An app's name from its xdg app_id: the last dotted part, capitalised ("kitty" -> "Kitty",
/// "org.gnome.Console" -> "Console").
pub fn app_label(app_id: Option<&str>) -> String {
    let id = app_id.unwrap_or("").rsplit('.').next().unwrap_or("");
    let mut chars = id.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "A terminal".to_string(),
    }
}

/// "Kitty has a running command."; "Kitty and Foot have running commands."; three or more
/// take an Oxford comma; none: no sentence. Repeated names count once.
pub fn sentence(apps: &[String]) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for app in apps {
        if !names.contains(&app.as_str()) {
            names.push(app);
        }
    }
    match names.as_slice() {
        [] => None,
        [one] => Some(format!("{one} has a running command.")),
        [first, second] => Some(format!("{first} and {second} have running commands.")),
        [rest @ .., last] => Some(format!("{}, and {last} have running commands.", rest.join(", "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const PTS1: i32 = 34817;
    const PTS2: i32 = 34818;

    struct FakeProc(PathBuf);

    impl FakeProc {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("spatil-running-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::create_dir_all(dir.join("self")).unwrap();
            std::fs::write(dir.join("uptime"), "1.0 1.0\n").unwrap();
            Self(dir)
        }

        fn add(&self, pid: u32, comm: &str, ppid: u32, pgrp: i32, tty: i32, tpgid: i32) -> &Self {
            let d = self.0.join(pid.to_string());
            std::fs::create_dir_all(&d).unwrap();
            let line = format!("{pid} ({comm}) S {ppid} {pgrp} {pgrp} {tty} {tpgid} 4194304 100 0 0 0 1 2 0 0 20 0 1 0 1000 1000 100\n");
            std::fs::write(d.join("stat"), line).unwrap();
            self
        }
    }

    impl Drop for FakeProc {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn stat_lines_parse_even_with_odd_comms() {
        let s = parse_stat("4242 (tmux: server (1)) S 1 4242 4242 0 -1 4194560 0").unwrap();
        assert_eq!(s, Stat { pid: 4242, comm: "tmux: server (1)".into(), ppid: 1, pgrp: 4242, tty_nr: 0, tpgid: -1 });
        assert_eq!(parse_stat("garbage"), None);
        assert_eq!(parse_stat("12 (x) S 1"), None);
    }

    #[test]
    fn an_idle_shell_is_not_a_running_command() {
        let p = FakeProc::new("idle");
        p.add(100, "kitty", 1, 100, 0, -1).add(101, "zsh", 100, 101, PTS1, 101);
        assert_eq!(running(&p.0, &[100]), Vec::<u32>::new());
    }

    #[test]
    fn a_foreground_job_in_the_terminal_is() {
        let p = FakeProc::new("vim");
        p.add(100, "kitty", 1, 100, 0, -1).add(101, "zsh", 100, 101, PTS1, 200).add(200, "vim", 101, 200, PTS1, 200);
        assert_eq!(running(&p.0, &[100]), vec![100]);
    }

    #[test]
    fn a_script_counts_through_its_children() {
        let p = FakeProc::new("script");
        p.add(100, "foot", 1, 100, 0, -1)
            .add(101, "fish", 100, 101, PTS1, 300)
            .add(300, "bash", 101, 300, PTS1, 300)
            .add(301, "sleep", 300, 300, PTS1, 300);
        assert_eq!(running(&p.0, &[100]), vec![100]);
    }

    #[test]
    fn a_background_job_is_not_a_running_command() {
        let p = FakeProc::new("bg");
        p.add(100, "kitty", 1, 100, 0, -1).add(101, "bash", 100, 101, PTS1, 101).add(400, "make", 101, 400, PTS1, 101);
        assert_eq!(running(&p.0, &[100]), Vec::<u32>::new());
    }

    #[test]
    fn every_listed_shell_is_ignored() {
        for shell in SHELLS {
            let p = FakeProc::new(&format!("shell-{shell}"));
            p.add(100, "kitty", 1, 100, 0, -1).add(101, "bash", 100, 101, PTS1, 500).add(500, shell, 101, 500, PTS1, 500);
            assert!(running(&p.0, &[100]).is_empty(), "{shell}");
        }
    }

    #[test]
    fn an_app_started_from_a_terminal_is_not_its_own_running_command() {
        let p = FakeProc::new("launched");
        p.add(600, "firefox", 101, 600, PTS2, 600).add(601, "Isolated Web Co", 600, 600, PTS2, 600);
        assert!(running(&p.0, &[600]).is_empty());
    }

    #[test]
    fn several_windows_and_unknown_pids() {
        let p = FakeProc::new("many");
        p.add(100, "kitty", 1, 100, 0, -1).add(101, "zsh", 100, 101, PTS1, 200).add(200, "htop", 101, 200, PTS1, 200);
        p.add(700, "foot", 1, 700, 0, -1).add(701, "bash", 700, 701, PTS2, 701);
        assert_eq!(running(&p.0, &[700, 100, 100, 9999]), vec![100]);
        assert!(running(Path::new("/nonexistent/proc"), &[100]).is_empty());
    }

    #[test]
    fn app_ids_read_as_names() {
        assert_eq!(app_label(Some("kitty")), "Kitty");
        assert_eq!(app_label(Some("org.gnome.Console")), "Console");
        assert_eq!(app_label(Some("foot")), "Foot");
        assert_eq!(app_label(None), "A terminal");
    }

    #[test]
    fn the_sentence_names_the_apps() {
        assert_eq!(sentence(&[]), None);
        assert_eq!(sentence(&["Kitty".into()]).as_deref(), Some("Kitty has a running command."));
        assert_eq!(sentence(&["Kitty".into(), "Kitty".into()]).as_deref(), Some("Kitty has a running command."));
        assert_eq!(sentence(&["Kitty".into(), "Foot".into()]).as_deref(), Some("Kitty and Foot have running commands."));
        assert_eq!(
            sentence(&["Kitty".into(), "Foot".into(), "Alacritty".into()]).as_deref(),
            Some("Kitty, Foot, and Alacritty have running commands.")
        );
    }
}
