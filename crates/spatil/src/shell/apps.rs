//! The apps in the drawer: read and their icons drawn on a thread, again when a folder changes.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::Duration;

use notify::{EventKind, RecursiveMode, Watcher};
use smithay::reexports::calloop::channel::{Event, Sender as Reports, channel};
use spatil_config::SessionState;
use spatil_shell::drawer::{DrawerApp, Shelf, icon_key, icon_size};
use spatil_services::apps::{self, App};
use spatil_services::tray::TrayPixmap;
use spatil_services::tray::icon::icon_fitted;

use crate::shell::host::since_1970;
use crate::state::SpatilState;

/// An install touches many files; the folders are read again once they have been still this long.
const SETTLES: Duration = Duration::from_millis(500);
/// How many icons go to the GPU in one frame.
const UPLOADS: usize = 8;

enum Ask {
    /// Something in the folders is different.
    Changed,
    /// Icons are wanted this many times their size.
    Scale(f32),
}

enum Report {
    Apps(Vec<App>),
    /// An app's icon by its texture key.
    Icon(String, TrayPixmap),
}

#[derive(Default)]
pub struct AppsRuntime {
    pub list: Vec<App>,
    worker: Option<Sender<Ask>>,
    scale: f32,
    icons: VecDeque<(String, TrayPixmap)>,
}

impl SpatilState {
    /// Every frame: the first reading, the icons at the drawer's scale, and those that have come.
    /// True: more icons wait for a frame.
    pub(crate) fn tick_apps(&mut self) -> bool {
        if !self.shell.params.enabled || self.shell.sampled || !super::services::live_services() {
            return false;
        }
        if self.apps.worker.is_none() {
            self.shell.set_pins(SessionState::load().shell.pinned_apps);
            self.weigh_apps();
            self.apps.worker = Some(self.start_reading_apps());
        }
        // The sharpest of the monitors, so opening on another one draws nothing again.
        let scale = self.outputs.iter().map(|slot| slot.shell_scale(self.config.seeing.size) as f32).fold(1.0, f32::max);
        if (scale - self.apps.scale).abs() > 1e-3
            && let Some(worker) = &self.apps.worker
        {
            self.apps.scale = scale;
            let _ = worker.send(Ask::Scale(scale));
        }
        for (key, icon) in self.apps.icons.drain(..UPLOADS.min(self.apps.icons.len())) {
            self.wgpu_state.hud.upload_tray_icon(key, icon.width, icon.height, &icon.bgra);
        }
        !self.apps.icons.is_empty()
    }

    fn start_reading_apps(&mut self) -> Sender<Ask> {
        let (reports, rx) = channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| match event {
            Event::Msg(Report::Apps(list)) => {
                state.wake("the list of apps");
                state.apps_read(list);
            }
            Event::Msg(Report::Icon(key, icon)) => {
                state.wake("an app's icon");
                state.apps.icons.push_back((key, icon));
            }
            Event::Closed => {}
        });
        if let Err(err) = inserted {
            tracing::warn!("the drawer has no apps: {err}");
        }
        let (asks, asked) = std::sync::mpsc::channel();
        let to_itself = asks.clone();
        if let Err(err) = std::thread::Builder::new().name("spatil-apps".into()).spawn(move || work(&asked, to_itself, &reports)) {
            tracing::warn!("no thread to read the apps on: {err}");
        }
        asks
    }

    fn apps_read(&mut self, list: Vec<App>) {
        tracing::info!("{} apps in the drawer", list.len());
        let shown = |app: &App| DrawerApp {
            id: app.id.clone(),
            name: app.name.clone(),
            kind: app.generic.clone().unwrap_or_default(),
            keywords: app.keywords.clone(),
        };
        self.shell.set_apps(list.iter().map(shown).collect());
        let there: HashSet<&str> = list.iter().map(|app| app.id.as_str()).collect();
        let gone = |key: &String| {
            let id = key.strip_prefix("app:").and_then(|key| key.split_once(':')).map(|(_, id)| id);
            id.is_some_and(|id| !there.contains(id))
        };
        self.wgpu_state.hud.tray_icons.retain(|key, _| !gone(key));
        self.apps.icons.retain(|(key, _)| !gone(key));
        self.apps.list = list;
    }

    /// How much each app counts today. What is too old is forgotten.
    pub(crate) fn weigh_apps(&mut self) {
        let (today, days) = (today(), self.config.search.remember_days);
        let mut state = SessionState::load();
        if state.shell.picked_apps.forget(today, days) {
            state.save();
        }
        self.shell.set_habits(state.shell.picked_apps.weights(today, days));
    }

    pub(crate) fn count_pick(&mut self, id: &str) {
        let (today, days) = (today(), self.config.search.remember_days);
        if days <= 0.0 {
            return;
        }
        let mut state = SessionState::load();
        state.shell.picked_apps.pick(id, today, days);
        state.save();
        self.shell.set_habits(state.shell.picked_apps.weights(today, days));
    }

    pub(crate) fn save_pins(&mut self, pins: Vec<String>) {
        let mut state = SessionState::load();
        state.shell.pinned_apps = pins;
        state.save();
    }
}

fn today() -> u32 {
    (since_1970().as_secs() / 86_400) as u32
}

fn work(asks: &Receiver<Ask>, to_itself: Sender<Ask>, reports: &Reports<Report>) {
    let folders = apps::session_folders();
    let mut watch = Watch::new(folders.clone(), to_itself);
    let read = || apps::read(&folders, apps::locale().as_deref(), apps::on_path);
    let mut list = read();
    if reports.send(Report::Apps(list.clone())).is_err() {
        return;
    }
    let mut scale = None;
    let mut drawn: HashSet<(String, String)> = HashSet::new();
    let mut left: VecDeque<usize> = VecDeque::new();
    loop {
        let ask = match left.is_empty() {
            true => match asks.recv() {
                Ok(ask) => Some(ask),
                Err(_) => return,
            },
            false => match asks.try_recv() {
                Ok(ask) => Some(ask),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            },
        };
        match ask {
            Some(Ask::Scale(wanted)) => {
                scale = Some(wanted);
                drawn.clear();
                left = (0..list.len()).collect();
            }
            Some(Ask::Changed) => {
                loop {
                    match asks.recv_timeout(SETTLES) {
                        Ok(Ask::Changed) => {}
                        Ok(Ask::Scale(wanted)) => {
                            scale = Some(wanted);
                            drawn.clear();
                        }
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                watch.look_again();
                let now = read();
                left = (0..now.len()).collect();
                if now != list {
                    list = now;
                    if reports.send(Report::Apps(list.clone())).is_err() {
                        return;
                    }
                }
            }
            None => {
                let (Some(scale), Some(app)) = (scale, left.pop_front().and_then(|i| list.get(i))) else { continue };
                let Some(name) = &app.icon else { continue };
                if !drawn.insert((app.id.clone(), name.clone())) {
                    continue;
                }
                let sized = |shelf: Shelf| icon_fitted(name, (icon_size(shelf) * scale).round() as u32);
                let (Some(large), Some(small)) = (sized(Shelf::All), sized(Shelf::Found)) else { continue };
                let all = [(Shelf::Pinned, large.clone()), (Shelf::All, large), (Shelf::Found, small)];
                for (shelf, icon) in all {
                    if reports.send(Report::Icon(icon_key(shelf, &app.id), icon)).is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// The folders of desktop files, and the folders those would be made in.
struct Watch {
    watcher: Option<notify::RecommendedWatcher>,
    folders: Vec<PathBuf>,
    watched: HashSet<PathBuf>,
}

impl Watch {
    fn new(folders: Vec<PathBuf>, changed: Sender<Ask>) -> Self {
        let of_apps = folders.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else { return };
            let matters = matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_))
                && event.paths.iter().any(|path| {
                    path.extension().is_some_and(|end| end == "desktop") || of_apps.iter().any(|folder| folder.starts_with(path))
                });
            if matters {
                let _ = changed.send(Ask::Changed);
            }
        });
        let watcher = watcher.map_err(|err| tracing::warn!("new apps won't show until Spatil starts again: {err}")).ok();
        let mut watch = Self { watcher, folders, watched: HashSet::new() };
        watch.look_again();
        watch
    }

    /// Watches the folders there are now, and for each that isn't, the nearest one above it.
    fn look_again(&mut self) {
        let Some(watcher) = &mut self.watcher else { return };
        self.watched.retain(|path| path.is_dir());
        for folder in &self.folders {
            let Some(path) = folder.ancestors().find(|path| path.is_dir()) else { continue };
            if self.watched.contains(path) {
                continue;
            }
            let mode = if path == folder { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
            match watcher.watch(path, mode) {
                Ok(()) => {
                    self.watched.insert(path.to_path_buf());
                }
                Err(err) => tracing::debug!("cannot watch {}: {err}", path.display()),
            }
        }
    }
}
