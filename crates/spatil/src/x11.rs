//! X11 apps: the door they knock on, and the program that shows them, started by the first knock.

mod crashes;
mod door;
mod processes;

use std::io::Read;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use smithay::reexports::calloop::channel::{Event, channel};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::children::{self, ChildId};
use crate::handlers::foreign_toplevel_list::title_and_app_id;
use crate::scene::components::{Popup, WaylandSurface};
use crate::shell::launch;
use crate::state::SpatilState;
use crate::state::picks::NoX11;
use crashes::Crashes;
use door::Door;
use processes::X11App;

/// How long the program may take to say what it can do.
const ANSWERS_WITHIN: Duration = Duration::from_secs(5);
/// An app closes one window and opens the next, as after a splash screen: this long without any means it is done.
const DONE_AFTER: Duration = Duration::from_secs(3);
/// Its windows may be gone a moment before it is.
const JUST_NOW: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct X11 {
    /// The one apps are told of.
    door: Option<Door>,
    program: Program,
    running: Option<Running>,
    crashes: Crashes,
    /// After a crash, until it may start again.
    resting: bool,
    listening: [Option<RegistrationToken>; 2],
}

#[derive(Debug, Default, Clone, PartialEq)]
enum Program {
    /// Not asked yet, or it hasn't answered. Whoever knocks waits.
    #[default]
    Unknown,
    Works(PathBuf),
    Unusable(NoX11),
}

struct Running {
    child: ChildId,
    /// Its own door, once apps are told of another.
    door: Option<Door>,
    since: Instant,
    /// Known from their first window. One, unless the program connects more than once.
    clients: Vec<ClientId>,
    leader: i32,
    windows: Vec<ObjectId>,
    /// As of the last window that opened.
    apps: Vec<X11App>,
    asks: Asks,
    last_closed: Option<Instant>,
    /// It ends with its last window.
    retires: bool,
    told_to_end: bool,
}

/// Whether the X server is being asked who its apps are. One question at a time.
#[derive(PartialEq)]
enum Asks {
    Idle,
    Asking,
    /// Another window opened meanwhile.
    Again,
}

/// What a knock is answered with.
enum Answer {
    Start(PathBuf),
    No(NoX11),
    Later,
}

impl SpatilState {
    /// Before anything is started: what starts is told the number.
    pub(crate) fn open_x11_door(&mut self) {
        match Door::open(Path::new("/tmp")) {
            Ok(door) => {
                tracing::info!("X11 apps knock on DISPLAY={}", door.display());
                launch::set_child_display(Some(door.display()));
                self.x11.door = Some(door);
            }
            Err(err) => tracing::warn!("X11 apps can't open: {err}"),
        }
        self.ask_x11_program();
    }

    pub(crate) fn x11_config_changed(&mut self, old: spatil_config::X11) {
        let (on, was_on) = (self.config.x11.enabled, old.enabled);
        if old.program != self.config.x11.program {
            self.x11.crashes.forget();
            self.ask_x11_program();
        }
        let other_program = old.program != self.config.x11.program;
        if let Some(running) = self.x11.running.as_mut() {
            running.retires = !on || other_program || (running.retires && was_on);
        }
        if on != was_on {
            tracing::info!("X11 apps are {}", if on { "on" } else { "off" });
            self.change_x11_door(on);
        }
        self.listen_for_x11();
        self.x11_may_be_done();
    }

    /// While it is off, those already open keep their door, and new ones get one that turns them away.
    fn change_x11_door(&mut self, on: bool) {
        let Some(running) = self.x11.running.as_mut() else { return };
        let told = if on {
            let Some(door) = running.door.take() else { return };
            self.x11.door.insert(door)
        } else {
            match Door::open(Path::new("/tmp")) {
                Ok(door) => {
                    running.door = self.x11.door.replace(door);
                    self.x11.door.as_ref().unwrap()
                }
                Err(err) => return tracing::warn!("no second door for X11 apps: {err}"),
            }
        };
        launch::set_child_display(Some(told.display()));
        if self.activation_env.is_some() {
            crate::systemd::export_display();
        }
    }

    fn ask_x11_program(&mut self) {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let (program, error) = self.config.x11.program(&home);
        if let Some(error) = error {
            tracing::warn!("{error}");
        }
        self.x11.program = Program::Unknown;
        self.listen_for_x11();
        let Some(display) = self.x11.door.as_ref().map(Door::display) else { return };
        let (tx, rx) = channel();
        let asked = program.clone();
        let listens = self.loop_handle.insert_source(rx, move |event, _, state: &mut SpatilState| {
            state.wake("X11 apps");
            if let Event::Msg(answer) = event {
                state.x11_program_answered(&asked, answer);
            }
        });
        // It may hang, and nothing here can wait for it.
        let asks = std::thread::Builder::new().name("spatil-x11".into()).spawn(move || {
            let _ = tx.send(can_be_used(&program, &display));
        });
        if listens.is_err() || asks.is_err() {
            tracing::warn!("X11 apps can't open: nobody could ask the program that shows them");
        }
    }

    fn x11_program_answered(&mut self, program: &Path, answer: Result<(), NoX11>) {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        if self.config.x11.program(&home).0 != program {
            return;
        }
        self.x11.program = match answer {
            Ok(()) => Program::Works(program.to_path_buf()),
            Err(why) => {
                let what = if why == NoX11::TooOld { "is too old, or isn't what it should be" } else { "isn't installed" };
                tracing::info!("X11 apps can't open: {} {what}", program.display());
                Program::Unusable(why)
            }
        };
        self.listen_for_x11();
    }

    fn x11_answer(&self) -> Answer {
        match (&self.x11.program, self.config.x11.enabled) {
            (_, false) => Answer::No(NoX11::Off),
            _ if self.x11.resting => Answer::Later,
            (Program::Unknown, _) => Answer::Later,
            (Program::Unusable(why), _) => Answer::No(*why),
            (Program::Works(program), _) => Answer::Start(program.clone()),
        }
    }

    /// Listens at the door, unless nobody could be answered or somebody else answers there.
    fn listen_for_x11(&mut self) {
        for token in self.x11.listening.iter_mut().filter_map(Option::take) {
            self.loop_handle.remove(token);
        }
        let held = self.x11.running.as_ref().is_some_and(|running| running.door.is_none());
        if held || matches!(self.x11_answer(), Answer::Later) {
            return;
        }
        let Some(door) = &self.x11.door else { return };
        let fds = door.fds().map(|fd| fd.try_clone_to_owned());
        for (i, fd) in fds.into_iter().enumerate() {
            let source = match fd {
                Ok(fd) => Generic::new(fd, Interest::READ, Mode::Level),
                Err(err) => return tracing::warn!("X11 apps can't open: {err}"),
            };
            let inserted = self.loop_handle.insert_source(source, move |_, _, state: &mut SpatilState| Ok(state.x11_knock(i)));
            self.x11.listening[i] = inserted.map_err(|err| tracing::warn!("X11 apps can't open: {err}")).ok();
        }
    }

    fn x11_knock(&mut self, at: usize) -> PostAction {
        let answer = match self.x11_answer() {
            // It may have been installed since.
            Answer::No(NoX11::Missing) if self.x11_program_is_there() => Answer::Later,
            answer => answer,
        };
        if let Answer::No(why) = answer {
            for process in self.x11.door.as_ref().map(Door::turn_away).unwrap_or_default() {
                tracing::info!("process {process} wanted X11 and was turned away: {why:?}");
                self.turned_away_from_x11(process, why);
            }
            return PostAction::Continue;
        }
        // The source that calls this goes by what it returns.
        self.x11.listening[at] = None;
        for token in self.x11.listening.iter_mut().filter_map(Option::take) {
            self.loop_handle.remove(token);
        }
        match answer {
            Answer::Start(program) => self.start_x11(&program),
            _ => self.ask_x11_program(),
        }
        PostAction::Remove
    }

    fn x11_program_is_there(&self) -> bool {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        launch::on_path(&self.config.x11.program(&home).0.to_string_lossy())
    }

    /// Whoever knocked stays at the door until the X server lets them in.
    fn start_x11(&mut self, program: &Path) {
        let Some(door) = &self.x11.door else { return };
        let fds = door.fds().map(|fd| fd.as_raw_fd());
        let mut cmd = Command::new(program);
        cmd.arg(door.display());
        launch::apply_child_env(&mut cmd);
        cmd.env_remove("DISPLAY").env_remove("RUST_BACKTRACE").env_remove("RUST_LIB_BACKTRACE");
        cmd.stdin(Stdio::null()).stdout(Stdio::null());
        for fd in fds {
            cmd.arg("-listenfd").arg(fd.to_string());
        }
        children::own_group(&mut cmd);
        // SAFETY: fcntl is async-signal-safe, and the door outlives the start.
        unsafe {
            cmd.pre_exec(move || match fds.iter().all(|fd| libc::fcntl(*fd, libc::F_SETFD, 0) == 0) {
                true => Ok(()),
                false => Err(std::io::Error::last_os_error()),
            });
        }
        let since = Instant::now();
        let started = launch::start(&mut cmd).map_err(|err| err.to_string());
        let child = started.and_then(|child| {
            let id = self.children.track(&child, "xwayland-satellite").ok_or("it ended at once")?;
            Ok((child.id() as i32, id))
        });
        let (leader, child) = match child {
            Ok(child) => child,
            Err(err) => {
                tracing::warn!("could not start {}: {err}", program.display());
                return self.x11_crashed(since, false);
            }
        };
        tracing::info!("X11 apps: started {} (process {leader})", program.display());
        self.x11.running = Some(Running {
            child,
            door: None,
            since,
            clients: Vec::new(),
            leader,
            windows: Vec::new(),
            apps: Vec::new(),
            asks: Asks::Idle,
            last_closed: None,
            retires: false,
            told_to_end: false,
        });
        let ended = self.children.end_of(child).map(|end| Generic::new(end, Interest::READ, Mode::Level));
        let watched = ended.map(|end| self.loop_handle.insert_source(end, |_, _, state: &mut SpatilState| {
            state.wake("X11 apps");
            state.x11_ended();
            Ok(PostAction::Remove)
        }));
        if !matches!(watched, Some(Ok(_))) {
            tracing::warn!("nobody will notice when {} ends", program.display());
        }
    }

    fn x11_ended(&mut self) {
        let Some(running) = self.x11.running.take() else { return };
        self.children.prune();
        if running.told_to_end {
            tracing::info!("X11 apps: the last window closed, so the program that shows them ended");
            return self.listen_for_x11();
        }
        let had_windows = !running.windows.is_empty() || running.last_closed.is_some_and(|at| at.elapsed() < JUST_NOW);
        self.x11_crashed(running.since, had_windows);
    }

    fn x11_crashed(&mut self, since: Instant, had_windows: bool) {
        let (wait, says) = self.x11.crashes.add(since, Instant::now(), had_windows);
        tracing::warn!("the program that shows X11 apps stopped by itself; it may start again in {} s", wait.as_secs());
        if says && had_windows {
            self.post_own_notice("Your X11 apps have closed", "The program that shows them stopped by itself. You can open them again.", None);
        } else if says {
            self.post_own_notice("An X11 app couldn\u{2019}t open", "The program that shows such apps stopped by itself. Try again in a moment.", None);
        }
        self.x11.resting = true;
        let rested = self.loop_handle.insert_source(Timer::from_duration(wait), |_, _, state: &mut SpatilState| {
            state.wake("X11 apps");
            state.x11.resting = false;
            // It failed on them: with them still there it would start again at once.
            if let Some(door) = &state.x11.door {
                door.turn_away();
            }
            state.listen_for_x11();
            TimeoutAction::Drop
        });
        if rested.is_err() {
            self.x11.resting = false;
        }
    }

    /// Whether a window is an X11 app's. They all belong to the program that shows them, and none is its own.
    pub(crate) fn is_x11(&self, surface: &WlSurface) -> bool {
        let Some(running) = &self.x11.running else { return false };
        surface.client().is_some_and(|client| running.clients.contains(&client.id()))
    }

    pub(crate) fn x11_window_opened(&mut self, surface: &WlSurface) {
        let Some(client) = surface.client() else { return };
        let pid = client.get_credentials(&self.display_handle).map(|who| who.pid);
        let Some(running) = self.x11.running.as_mut() else { return };
        // SAFETY: getpgid only asks. The program may be a script that started the real one: they share a group.
        if !running.clients.contains(&client.id()) && pid.is_ok_and(|pid| unsafe { libc::getpgid(pid) } == running.leader) {
            running.clients.push(client.id());
        }
        if running.clients.contains(&client.id()) {
            running.windows.push(surface.id());
            self.ask_x11_apps();
        }
    }

    /// Asks the X server which process each app is.
    fn ask_x11_apps(&mut self) {
        let Some(running) = self.x11.running.as_mut() else { return };
        if running.asks != Asks::Idle {
            running.asks = Asks::Again;
            return;
        }
        let Some(display) = running.door.as_ref().or(self.x11.door.as_ref()).map(Door::display) else { return };
        let (leader, (tx, rx)) = (running.leader, channel());
        let listens = self.loop_handle.insert_source(rx, move |event, _, state: &mut SpatilState| {
            state.wake("X11 apps");
            let Some(running) = state.x11.running.as_mut().filter(|running| running.leader == leader) else { return };
            match event {
                Event::Msg(apps) => running.apps = apps,
                Event::Closed if std::mem::replace(&mut running.asks, Asks::Idle) == Asks::Again => state.ask_x11_apps(),
                Event::Closed => {}
            }
        });
        let asks = std::thread::Builder::new().name("spatil-x11".into()).spawn(move || match processes::apps(&display) {
            Ok(apps) => drop(tx.send(apps)),
            Err(err) => tracing::debug!("the X server didn't say whose windows it has: {err}"),
        });
        if listens.is_ok() && asks.is_ok() {
            running.asks = Asks::Asking;
        }
    }

    /// The process of an X11 window's app, as far as the X server has said and no other has its name.
    pub(crate) fn x11_process(&self, surface: &WlSurface) -> Option<u32> {
        processes::process_called(&self.x11.running.as_ref()?.apps, &title_and_app_id(surface).1, is_alive)
    }

    /// Every X11 app's process and name.
    pub(crate) fn x11_apps(&self) -> impl Iterator<Item = (u32, String)> {
        let apps = self.x11.running.iter().flat_map(|running| &running.apps);
        apps.filter(|app| is_alive(app.process)).map(|app| (app.process, app.name.clone()))
    }

    /// Its client may be gone already, so it is known by its own number.
    pub(crate) fn x11_window_closed(&mut self, surface: &WlSurface) {
        let Some(running) = self.x11.running.as_mut() else { return };
        let Some(at) = running.windows.iter().position(|id| *id == surface.id()) else { return };
        running.windows.swap_remove(at);
        running.last_closed = Some(Instant::now());
        self.x11_may_be_done();
    }

    fn x11_may_be_done(&mut self) {
        let done = |x11: &X11| x11.running.as_ref().is_some_and(|running| running.retires && running.windows.is_empty());
        if !done(&self.x11) {
            return;
        }
        let waited = self.loop_handle.insert_source(Timer::from_duration(DONE_AFTER), move |_, _, state: &mut SpatilState| {
            state.wake("X11 apps");
            let closed_lately = |running: &Running| running.last_closed.is_some_and(|at| at.elapsed() < DONE_AFTER);
            if done(&state.x11)
                && let Some(running) = state.x11.running.as_mut().filter(|running| !closed_lately(running))
            {
                running.told_to_end = true;
                state.children.kill(running.child);
            }
            TimeoutAction::Drop
        });
        if let Err(err) = waited {
            tracing::warn!("the program that shows X11 apps stays: {err}");
        }
    }

    pub(crate) fn x11_report(&self) -> serde_json::Value {
        let running = self.x11.running.as_ref();
        let state = match (running, self.x11_answer()) {
            (Some(running), _) if running.retires => "ending",
            (Some(_), _) => "running",
            (None, Answer::Start(_)) => "ready",
            (None, Answer::Later) if self.x11.resting => "crashed",
            (None, Answer::Later) => "checking",
            (None, Answer::No(NoX11::Off)) => "off",
            (None, Answer::No(NoX11::Missing)) => "missing",
            (None, Answer::No(NoX11::TooOld)) => "too_old",
        };
        let mut windows = self.world.query::<&WaylandSurface>().without::<&Popup>();
        let windows: Vec<_> = windows
            .iter()
            .filter(|(_, window)| self.is_x11(&window.surface))
            .map(|(_, window)| serde_json::json!({ "window_id": window.window_id, "app_id": title_and_app_id(&window.surface).1, "process": self.x11_process(&window.surface) }))
            .collect();
        serde_json::json!({
            "state": state,
            "display": self.x11.door.as_ref().map(Door::display),
            "program": self.config.x11.program,
            "pid": running.map(|running| running.leader),
            "windows": windows,
        })
    }
}

fn is_alive(process: u32) -> bool {
    Path::new("/proc").join(process.to_string()).exists()
}

/// Whether the program can take over a door that is open already.
fn can_be_used(program: &Path, display: &str) -> Result<(), NoX11> {
    if !launch::on_path(&program.to_string_lossy()) {
        return Err(NoX11::Missing);
    }
    // Spatil ignores SIGCHLD, so nobody can tell it how a child ended. The shell can, and says so.
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "\"$0\" \"$1\" --test-listenfd-support >/dev/null && echo yes"]).arg(program).arg(display);
    launch::apply_child_env(&mut cmd);
    cmd.env_remove("DISPLAY").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    children::own_group(&mut cmd);
    let mut child = launch::start(&mut cmd).map_err(|_| NoX11::Missing)?;
    let said = child.stdout.take().and_then(|out| read_within(out.into(), ANSWERS_WITHIN));
    if said.is_none() {
        // SAFETY: the group is the one just made for it, and it hasn't ended: its output is still open.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    }
    if said.is_some_and(|said| said.trim() == "yes") { Ok(()) } else { Err(NoX11::TooOld) }
}

/// All it says until it is done. None if that takes longer.
fn read_within(from: OwnedFd, within: Duration) -> Option<String> {
    let (mut from, by, mut said) = (std::fs::File::from(from), Instant::now() + within, Vec::new());
    loop {
        let left = by.saturating_duration_since(Instant::now()).as_millis() as i32;
        let mut poll = libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd.
        if left == 0 || unsafe { libc::poll(&mut poll, 1, left) } == 0 {
            return None;
        }
        let mut some = [0; 256];
        match from.read(&mut some) {
            Ok(0) => return String::from_utf8(said).ok(),
            Ok(n) => said.extend_from_slice(&some[..n]),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
#[path = "tests/x11.rs"]
mod tests;
