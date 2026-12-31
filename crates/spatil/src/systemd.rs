//! The session's activation environment (systemd user manager and D-Bus) and readiness.

use std::io::Read;
use std::process::{Command, Stdio};

/// What the session exports, so services started by systemd or D-Bus find this Spatil.
pub const EXPORTED: [&str; 5] = ["WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE", "XCURSOR_THEME", "XCURSOR_SIZE"];

/// Lets the portal's backend remember what it was allowed to show.
pub const PERSIST: &str = "XDPW_PERSIST_MODE";

/// The activation environment as Spatil found it, to put back on exit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationEnv {
    before: Vec<(String, Option<String>)>,
}

/// `systemctl --user show-environment`'s value for each of `names`. Values with special
/// characters come back as `$'…'`.
pub fn parse_show_environment(text: &str, names: &[&str]) -> Vec<(String, Option<String>)> {
    names
        .iter()
        .map(|name| {
            let value = text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')).map(unquote);
            (name.to_string(), value)
        })
        .collect()
}

fn unquote(value: &str) -> String {
    let Some(inner) = value.strip_prefix("$'").and_then(|v| v.strip_suffix('\'')) else {
        return value.to_string();
    };
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// What restoring does: the variables to set back, and the ones that were never set.
pub fn restore_plan(before: &[(String, Option<String>)]) -> (Vec<String>, Vec<String>) {
    let mut set = Vec::new();
    let mut unset = Vec::new();
    for (name, value) in before {
        match value {
            Some(value) => set.push(format!("{name}={value}")),
            None => unset.push(name.clone()),
        }
    }
    (set, unset)
}

/// Runs a command to completion with the child environment, logging what it printed on stderr.
/// Spatil ignores SIGCHLD, so there is no exit status to read: stderr's end is the exit.
fn run(program: &str, args: &[String]) -> bool {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    crate::shell::launch::apply_child_env(&mut cmd);
    let mut child = match crate::shell::launch::start(&mut cmd) {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!("session: could not run {program}: {err}");
            return false;
        }
    };
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    let stderr = stderr.trim();
    if !stderr.is_empty() {
        tracing::warn!("session: {program} {}: {stderr}", args.join(" "));
    }
    stderr.is_empty()
}

fn show_environment() -> Option<String> {
    let mut cmd = Command::new("systemctl");
    cmd.args(["--user", "show-environment"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::shell::launch::start(&mut cmd).ok()?;
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some(out)
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

impl ActivationEnv {
    /// Exports `EXPORTED` from the child environment, and `DISPLAY` or its absence, remembering
    /// what was there. Blocks until both managers have it, so nothing activates too early.
    pub fn import() -> Self {
        let mut names: Vec<&str> = EXPORTED.to_vec();
        names.extend(["DISPLAY", PERSIST]);
        let before = match show_environment() {
            Some(text) => parse_show_environment(&text, &names),
            None => {
                tracing::warn!("session: systemctl --user show-environment failed; nothing to restore on exit");
                names.iter().map(|n| (n.to_string(), None)).collect()
            }
        };
        let mut exported = EXPORTED.to_vec();
        let ours = display_of_children();
        exported.extend(ours.iter().map(|_| "DISPLAY"));
        let mut args = strings(&["--user", "import-environment"]);
        args.extend(strings(&exported));
        run("systemctl", &args);
        let mut args = strings(&["--systemd"]);
        args.extend(strings(&exported));
        run("dbus-update-activation-environment", &args);
        let had_display = before.iter().any(|(n, v)| n == "DISPLAY" && v.is_some());
        let removed = had_display && ours.is_none();
        if removed {
            // D-Bus can only set: an empty DISPLAY fails the same way an absent one does.
            run("dbus-update-activation-environment", &strings(&["DISPLAY="]));
            run("systemctl", &strings(&["--user", "unset-environment", "DISPLAY"]));
        }
        let mut exported = exported.join(", ");
        if removed {
            exported.push_str("; DISPLAY removed");
        }
        tracing::info!("session: exported {exported} to systemd and D-Bus");
        Self { before }
    }

    /// Puts back what `import` found: old values set again, the rest unset.
    pub fn restore(self) {
        let (set, unset) = restore_plan(&self.before);
        if !set.is_empty() {
            let mut args = strings(&["--systemd"]);
            args.extend(set);
            run("dbus-update-activation-environment", &args);
        }
        if !unset.is_empty() {
            let mut args = strings(&["--user", "unset-environment"]);
            args.extend(unset);
            run("systemctl", &args);
        }
        tracing::info!("session: activation environment restored");
    }
}

fn display_of_children() -> Option<String> {
    use crate::shell::launch::{current_child_env, resolved};
    resolved(&current_child_env()).into_iter().find(|(name, _)| name == "DISPLAY")?.1
}

/// Tells systemd and D-Bus that apps knock elsewhere now.
pub fn export_display() {
    if let Some(display) = display_of_children() {
        run("dbus-update-activation-environment", &strings(&["--systemd", &format!("DISPLAY={display}")]));
    }
}

/// Sets or removes one variable for what systemd starts from now on.
pub fn export(name: &str, value: Option<&str>) {
    match value {
        Some(value) => run("systemctl", &strings(&["--user", "set-environment", &format!("{name}={value}")])),
        None => run("systemctl", &strings(&["--user", "unset-environment", name])),
    };
}

/// Stops user units and waits for them. D-Bus starts them again when somebody asks.
pub fn stop_units(units: &[String]) {
    let mut args = strings(&["--user", "stop"]);
    args.extend_from_slice(units);
    run("systemctl", &args);
}

/// Tells systemd the session is up (`Type=notify`), when started as a service.
pub fn notify_ready() {
    let Some(path) = std::env::var_os("NOTIFY_SOCKET") else { return };
    let path = path.to_string_lossy().into_owned();
    match send_notify(&path, b"READY=1") {
        Ok(()) => tracing::info!("session: told systemd READY=1"),
        Err(err) => tracing::warn!("session: sd_notify to {path} failed: {err}"),
    }
}

fn send_notify(path: &str, message: &[u8]) -> std::io::Result<()> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};
    let socket = UnixDatagram::unbound()?;
    let addr = match path.strip_prefix('@') {
        Some(name) => SocketAddr::from_abstract_name(name.as_bytes())?,
        None => SocketAddr::from_pathname(path)?,
    };
    socket.send_to_addr(message, &addr)?;
    Ok(())
}

#[cfg(test)]
#[path = "tests/systemd.rs"]
mod tests;
