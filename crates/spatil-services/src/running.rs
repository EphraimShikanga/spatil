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
#[path = "tests/running.rs"]
mod tests;
