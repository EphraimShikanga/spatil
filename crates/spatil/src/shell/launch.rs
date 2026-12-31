use std::collections::BTreeMap;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::Mutex;

use spatil_config::ShellConfig;
use spatil_services::apps::{self, App};

use crate::shell::module::ModuleId;

/// What everything Spatil starts is told, beyond what it inherits.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChildEnv {
    /// The Wayland socket's name, `WAYLAND_DISPLAY`.
    pub socket: Option<String>,
    /// The IPC socket's name, `SPATIL_SOCKET`.
    pub ipc: Option<String>,
    /// Our X display, `DISPLAY`. Without one, an X11 app would open in the desktop Spatil runs in.
    pub display: Option<String>,
    pub cursor: Option<(String, u32)>,
    /// `[session] child_env`: a value sets, an empty string removes.
    pub overrides: BTreeMap<String, String>,
}

/// Toolkits that pick X11 or their own backend unless told Wayland is there. With an X display they
/// may fall back to it.
const HINTS: [(&str, &str, &str); 4] = [
    ("ELECTRON_OZONE_PLATFORM_HINT", "wayland", "auto"),
    ("QT_QPA_PLATFORM", "wayland", "wayland;xcb"),
    ("SDL_VIDEODRIVER", "wayland", "wayland,x11"),
    ("MOZ_ENABLE_WAYLAND", "1", "1"),
];
/// Java draws nothing in a window whose frame isn't drawn by an X11 window manager it knows.
const JAVA_HINT: (&str, &str) = ("_JAVA_AWT_WM_NONREPARENTING", "1");

/// Every variable a child gets, in order: `Some` sets it, `None` removes it. A later entry
/// for the same name wins.
pub fn child_env(env: &ChildEnv) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    let mut put = |k: &str, v: Option<String>| out.push((k.to_string(), v));
    if let Some(socket) = &env.socket {
        put("WAYLAND_DISPLAY", Some(socket.clone()));
    }
    if let Some(ipc) = &env.ipc {
        put("SPATIL_SOCKET", Some(ipc.clone()));
    }
    put("XDG_CURRENT_DESKTOP", Some("spatil".into()));
    put("XDG_SESSION_TYPE", Some("wayland".into()));
    put("DISPLAY", env.display.clone());
    put("NOTIFY_SOCKET", None);
    for (k, wayland, either) in HINTS {
        put(k, Some(if env.display.is_some() { either } else { wayland }.into()));
    }
    if env.display.is_some() {
        put(JAVA_HINT.0, Some(JAVA_HINT.1.into()));
    }
    if let Some((theme, size)) = &env.cursor {
        put("XCURSOR_THEME", Some(theme.clone()));
        put("XCURSOR_SIZE", Some(size.to_string()));
    }
    for (k, v) in &env.overrides {
        put(k, (!v.is_empty()).then(|| v.clone()));
    }
    out
}

/// `child_env` with each name once, at its last value, in first-seen order.
pub fn resolved(env: &ChildEnv) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for (k, v) in child_env(env) {
        match out.iter_mut().find(|(name, _)| *name == k) {
            Some(slot) => slot.1 = v,
            None => out.push((k, v)),
        }
    }
    out
}

static CHILD_ENV: Mutex<Option<ChildEnv>> = Mutex::new(None);

fn with_child_env(f: impl FnOnce(&mut ChildEnv)) {
    f(CHILD_ENV.lock().unwrap().get_or_insert_with(ChildEnv::default));
}

/// Spatil's own environment is left alone: setting variables with worker threads running is
/// unsound. Children are told instead.
pub fn set_child_cursor(theme: &str, size: u32) {
    with_child_env(|env| env.cursor = Some((theme.to_string(), size)));
}

pub fn set_child_sockets(socket: &str, ipc: &str) {
    with_child_env(|env| {
        env.socket = Some(socket.to_string());
        env.ipc = Some(ipc.to_string());
    });
}

pub fn set_child_display(display: Option<String>) {
    with_child_env(|env| env.display = display);
}

pub fn set_child_overrides(overrides: &BTreeMap<String, String>) {
    with_child_env(|env| env.overrides = overrides.clone());
}

pub fn current_child_env() -> ChildEnv {
    CHILD_ENV.lock().unwrap().clone().unwrap_or_default()
}

/// The environment, and default signals: Spatil ignores SIGCHLD and blocks SIGTERM and SIGINT
/// for its signalfd, and a program would otherwise inherit both.
pub fn apply_child_env(cmd: &mut Command) {
    for (k, v) in child_env(&current_child_env()) {
        match v {
            Some(v) => cmd.env(k, v),
            None => cmd.env_remove(k),
        };
    }
    // SAFETY: only async-signal-safe libc calls run between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            libc::signal(libc::SIGCHLD, libc::SIG_DFL);
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::pthread_sigmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            Ok(())
        });
    }
}

/// Starts a program that may not exist. When it can't be started, std waits for the child it made and panics if
/// the kernel has reaped it already, as it does while SIGCHLD is ignored.
pub fn start(cmd: &mut Command) -> std::io::Result<Child> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // SAFETY: only the default and the handler that was there are ever set.
    let before = unsafe { libc::signal(libc::SIGCHLD, libc::SIG_DFL) };
    let started = cmd.spawn();
    unsafe { libc::signal(libc::SIGCHLD, before) };
    if let (Ok(child), libc::SIG_IGN) = (&started, before) {
        // One that ended in between would stay a zombie.
        unsafe { libc::waitpid(child.id() as i32, std::ptr::null_mut(), libc::WNOHANG) };
    }
    started
}

/// The IPC `child_env` reply.
pub fn child_env_report() -> serde_json::Value {
    let mut set = serde_json::Map::new();
    let mut unset = Vec::new();
    for (k, v) in resolved(&current_child_env()) {
        match v {
            Some(v) => {
                set.insert(k, v.into());
            }
            None => unset.push(serde_json::Value::from(k)),
        }
    }
    serde_json::json!({ "set": set, "unset": unset })
}

pub fn shell_command(command: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(command);
    apply_child_env(&mut cmd);
    cmd
}

/// An app's own command, started without a shell.
pub fn app_command(app: &App) -> Result<Command, String> {
    let own = current_child_env().overrides.get("TERMINAL").cloned().or_else(|| std::env::var("TERMINAL").ok());
    let words = match app.terminal {
        true => apps::in_terminal(&app.command, own.as_deref(), apps::on_path).ok_or("there is no terminal to run it in")?,
        false => app.command.clone(),
    };
    let (program, arguments) = words.split_first().ok_or("it has no command")?;
    let mut cmd = Command::new(program);
    cmd.args(arguments);
    if let Some(folder) = app.folder.as_deref().filter(|folder| folder.is_dir()) {
        cmd.current_dir(folder);
    }
    apply_child_env(&mut cmd);
    Ok(cmd)
}

fn candidates(id: &ModuleId) -> &'static [&'static str] {
    match id {
        ModuleId::Network => &[
            "nm-connection-editor",
            "gnome-control-center wifi",
            "plasma-open-settings",
        ],
        ModuleId::Bluetooth => &[
            "blueman-manager",
            "overskride",
            "blueberry",
            "gnome-control-center bluetooth",
        ],
        ModuleId::Audio => &["pwvucontrol", "pavucontrol", "gnome-control-center sound"],
        ModuleId::Battery => &["gnome-power-statistics"],
        ModuleId::Tray(_) | ModuleId::Orb => &[],
    }
}

fn configured<'a>(id: &ModuleId, shell: &'a ShellConfig) -> Option<&'a str> {
    let value = match id {
        ModuleId::Network => &shell.commands.network,
        ModuleId::Bluetooth => &shell.commands.bluetooth,
        ModuleId::Audio => &shell.commands.audio,
        ModuleId::Battery => &shell.commands.battery,
        ModuleId::Tray(_) | ModuleId::Orb => return None,
    };
    (!value.trim().is_empty()).then_some(value.as_str())
}

pub fn on_path(binary: &str) -> bool {
    if binary.contains('/') {
        return Path::new(binary).is_file();
    }
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(binary).is_file())
}

pub fn resolve(id: &ModuleId, shell: &ShellConfig) -> Option<String> {
    if let Some(configured) = configured(id, shell) {
        return Some(configured.to_string());
    }
    candidates(id)
        .iter()
        .find(|command| command.split_whitespace().next().is_some_and(on_path))
        .map(|command| command.to_string())
}

pub fn spawn(command: &str) -> bool {
    match start(&mut shell_command(command)) {
        Ok(_) => {
            tracing::info!("launched {command:?}");
            true
        }
        Err(err) => {
            tracing::warn!("could not launch {command:?}: {err}");
            false
        }
    }
}

pub fn describe_missing(id: &ModuleId) -> String {
    let options = candidates(id);
    if options.is_empty() {
        return format!("no control application is defined for the {id:?} module");
    }
    format!(
        "no control application found for the {id:?} module; install one of {} \
         or set [shell.commands] in spatil.toml",
        options
            .iter()
            .map(|c| c.split_whitespace().next().unwrap_or(c))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

#[cfg(test)]
#[path = "../tests/shell/launch.rs"]
mod tests;
