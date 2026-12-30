//! Screenshots and bug bundles: the next frame rendered offscreen, read back, written off the loop.

pub mod orders;
pub mod sessions;
pub mod window;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use smithay::reexports::calloop::channel::{Event, Sender, channel};
use spatil_hud::render::snapshot::{Readback, rgba_rows, write_png};

use crate::state::SpatilState;

/// A readback not mapped by then has failed.
const READBACK_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Screenshot,
    BugBundle,
}

impl Kind {
    pub fn command(self) -> &'static str {
        match self {
            Self::Screenshot => "screenshot",
            Self::BugBundle => "bug_bundle",
        }
    }

    fn saved(self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot saved",
            Self::BugBundle => "Bug bundle saved",
        }
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub kind: Kind,
    pub result: Result<PathBuf, String>,
}

struct Target {
    texture: wgpu::Texture,
    readback: Readback,
}

/// A screenshot of one output (`None` is the primary), or a bundle of all.
#[derive(Debug, Clone, PartialEq)]
struct Request {
    kind: Kind,
    output: Option<String>,
}

type Mapped = Arc<Mutex<Option<Result<(), String>>>>;

struct InFlight {
    requests: Vec<Request>,
    /// The outputs drawn, primary first when it is one of them.
    shots: Vec<(String, Mapped)>,
    started: Instant,
    stamp: String,
    scene: Option<serde_json::Value>,
}

#[derive(Default)]
pub struct Capture {
    /// Pictures for apps.
    pub orders: orders::Orders,
    pending: Vec<Request>,
    in_flight: Option<InFlight>,
    /// One offscreen target per output name, kept between captures.
    targets: std::collections::HashMap<String, Target>,
    done: Option<Sender<Outcome>>,
}

/// Local time as `YYYY-MM-DD_HH-MM-SS`.
pub fn stamp_now() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r writes only into `tm`, which outlives the call.
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return format!("unix-{now}");
    }
    stamp(tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

pub fn stamp(year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32) -> String {
    format!("{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}")
}

pub fn expired(deadline_ms: u64, now_ms: u64) -> bool {
    now_ms > deadline_ms
}

/// A capture's `text`: a number is the deadline, a word the output.
pub fn capture_args(text: &str) -> (Option<u64>, Option<String>) {
    let mut deadline = None;
    let mut output = None;
    for word in text.split_whitespace() {
        match word.parse::<u64>() {
            Ok(ms) => deadline = Some(ms),
            Err(_) => output = Some(word.to_string()),
        }
    }
    (deadline, output)
}

/// `$XDG_PICTURES_DIR/Spatil`, else `~/Pictures/Spatil`.
pub fn screenshot_dir(pictures: Option<&str>, home: &Path) -> PathBuf {
    match pictures.filter(|p| !p.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("Spatil"),
        None => home.join("Pictures/Spatil"),
    }
}

/// `$SPATIL_BUGS_DIR`, else `$XDG_STATE_HOME/spatil/bugs`, else `~/.local/state/spatil/bugs`.
pub fn bugs_dir(chosen: Option<&str>, state: Option<&str>, home: &Path) -> PathBuf {
    if let Some(dir) = chosen.filter(|p| !p.is_empty()) {
        return PathBuf::from(dir);
    }
    match state.filter(|p| !p.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("spatil/bugs"),
        None => home.join(".local/state/spatil/bugs"),
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// `base` + `suffix` in `dir`, or `base-2`, `base-3`… when that name is taken.
pub fn unique_path(dir: &Path, base: &str, suffix: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(format!("{base}{suffix}"));
    if !taken(&first) {
        return first;
    }
    (2..).map(|n| dir.join(format!("{base}-{n}{suffix}"))).find(|p| !taken(p)).unwrap()
}

/// Points `<dir>/latest` at `target` (a name inside `dir`), replacing any old link in one rename.
fn point_latest(dir: &Path, target: &Path) -> Result<(), String> {
    let name = target.file_name().ok_or("bundle has no name")?;
    let tmp = dir.join(format!(".latest-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(name, &tmp).map_err(|e| format!("latest link: {e}"))?;
    std::fs::rename(&tmp, dir.join("latest")).map_err(|e| format!("latest link: {e}"))
}

/// One output's frame, read back.
pub struct Frame {
    pub output: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// `spatil-<stamp>.png`, or `spatil-<stamp>-<output>.png` when one was named.
fn write_screenshot(stamp: &str, named: bool, frame: &Frame) -> Result<PathBuf, String> {
    let dir = screenshot_dir(std::env::var("XDG_PICTURES_DIR").ok().as_deref(), &home());
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let base = match named {
        true => format!("spatil-{stamp}-{}", frame.output),
        false => format!("spatil-{stamp}"),
    };
    let path = unique_path(&dir, &base, ".png", |p| p.exists());
    write_png(&path, frame.width, frame.height, &frame.rgba)?;
    Ok(path)
}

/// `frame.png` (the first frame: the primary), `frame-<output>.png` for each, `scene.json`
/// and `log.txt` in a new folder, which `latest` then points at.
pub fn write_bundle(bugs: &Path, stamp: &str, frames: &[Frame], scene: &serde_json::Value, log: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(bugs).map_err(|e| format!("{}: {e}", bugs.display()))?;
    let dir = unique_path(bugs, stamp, "", |p| p.exists());
    std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let primary = frames.first().ok_or("no frame to save")?;
    write_png(&dir.join("frame.png"), primary.width, primary.height, &primary.rgba)?;
    for frame in frames {
        write_png(&dir.join(format!("frame-{}.png", frame.output)), frame.width, frame.height, &frame.rgba)?;
    }
    let json = serde_json::to_string_pretty(scene).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("scene.json"), json + "\n").map_err(|e| format!("scene.json: {e}"))?;
    std::fs::write(dir.join("log.txt"), log).map_err(|e| format!("log.txt: {e}"))?;
    point_latest(bugs, &dir)?;
    Ok(dir)
}

struct Padded {
    output: String,
    padded: Vec<u8>,
    width: u32,
    height: u32,
    padded_row: u32,
    format: wgpu::TextureFormat,
}

struct Job {
    requests: Vec<Request>,
    /// Same order as the in-flight shots.
    frames: Vec<Padded>,
    stamp: String,
    scene: Option<serde_json::Value>,
}

impl Job {
    fn run(self, done: Sender<Outcome>) {
        let frames: Result<Vec<Frame>, String> = self
            .frames
            .iter()
            .map(|f| {
                let rgba = rgba_rows(&f.padded, f.width, f.padded_row, f.format)?;
                Ok(Frame { output: f.output.clone(), width: f.width, height: f.height, rgba })
            })
            .collect();
        for request in self.requests {
            let result = frames.as_ref().map_err(Clone::clone).and_then(|frames| match request.kind {
                Kind::Screenshot => {
                    let frame = match &request.output {
                        Some(name) => frames.iter().find(|f| &f.output == name),
                        None => frames.first(),
                    };
                    write_screenshot(&self.stamp, request.output.is_some(), frame.ok_or("the output was not drawn")?)
                }
                Kind::BugBundle => {
                    let bugs = bugs_dir(
                        std::env::var("SPATIL_BUGS_DIR").ok().as_deref(),
                        std::env::var("XDG_STATE_HOME").ok().as_deref(),
                        &home(),
                    );
                    let scene = self.scene.clone().unwrap_or_default();
                    write_bundle(&bugs, &self.stamp, frames, &scene, &crate::log_ring::contents())
                }
            });
            let _ = done.send(Outcome { kind: request.kind, result });
        }
    }
}

impl SpatilState {
    /// Asks for a screenshot of the primary, or a bundle, of the next frame.
    pub fn request_capture(&mut self, kind: Kind) {
        self.request_capture_of(kind, None);
    }

    /// A screenshot of `output` (else the primary), or a bundle of every output; refused while
    /// locked or off screen.
    pub fn request_capture_of(&mut self, kind: Kind, output: Option<String>) {
        if self.session_locked() {
            return self.capture_finished(Outcome { kind, result: Err("the session is locked".into()) });
        }
        if !self.backend.active() {
            return self.capture_finished(Outcome { kind, result: Err("the output is not active (VT switched away)".into()) });
        }
        if self.capture.done.is_none() {
            let (tx, rx) = channel::<Outcome>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
                if let Event::Msg(outcome) = event {
                    state.capture_finished(outcome);
                }
            });
            if let Err(err) = inserted {
                return self.capture_finished(Outcome { kind, result: Err(format!("no capture channel: {err}")) });
            }
            self.capture.done = Some(tx);
        }
        if let Some(name) = output.as_deref().filter(|n| self.outputs.by_name(n).is_none()) {
            return self.capture_finished(Outcome { kind, result: Err(format!("no output called {name}")) });
        }
        let request = Request { kind, output: output.filter(|_| kind == Kind::Screenshot) };
        if !self.capture.pending.contains(&request) {
            self.capture.pending.push(request);
        }
    }

    /// IPC: `text` may hold a deadline in Unix milliseconds and an output's name, in any
    /// order. A request read after its deadline is dropped, because a host script that gave
    /// up waiting has made its own bundle by then.
    pub fn ipc_capture(&mut self, kind: Kind, text: Option<&str>) {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let (deadline, output) = capture_args(text.unwrap_or(""));
        if let Some(deadline) = deadline
            && expired(deadline, now_ms)
        {
            tracing::info!("dropping a {} request that arrived {} ms after its deadline", kind.command(), now_ms - deadline);
            return;
        }
        self.request_capture_of(kind, output);
    }

    /// After an output's frame: if a capture waits, draws every output it needs again,
    /// offscreen, now. Drawing changes no state, so they show the same moment. True: it did.
    pub fn render_capture(&mut self) -> bool {
        if self.capture.pending.is_empty() || self.capture.in_flight.is_some() {
            return false;
        }
        let requests = std::mem::take(&mut self.capture.pending);
        let names: Vec<String> = self
            .outputs
            .iter()
            .enumerate()
            .filter(|(i, slot)| {
                requests.iter().any(|r| match (&r.kind, &r.output) {
                    (Kind::BugBundle, _) => true,
                    (Kind::Screenshot, Some(name)) => name == slot.name(),
                    (Kind::Screenshot, None) => *i == 0,
                })
            })
            .map(|(_, slot)| slot.name().to_string())
            .collect();
        let mut shots = Vec::new();
        for name in names {
            match self.capture_output(&name) {
                Some(mapped) => shots.push((name, mapped)),
                None => tracing::warn!("capture: {name} has no frame to draw"),
            }
        }
        let scene = requests.iter().any(|r| r.kind == Kind::BugBundle).then(|| self.bundle_report());
        self.capture.in_flight = Some(InFlight { requests, shots, started: Instant::now(), stamp: stamp_now(), scene });
        true
    }

    /// Draws one output into its offscreen target and starts its readback.
    fn capture_output(&mut self, name: &str) -> Option<Mapped> {
        let index = self.outputs.index_of(name)?;
        let (width, height) = self.outputs.get(index)?.render_size;
        let gpu = &mut self.wgpu_state;
        let format = gpu.format;
        let fits = self.capture.targets.get(name).is_some_and(|t| {
            t.readback.width == width && t.readback.height == height && t.readback.format == format
        });
        if !fits {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("capture target"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let readback = Readback::new(&gpu.device, width, height, format);
            self.capture.targets.insert(name.to_string(), Target { texture, readback });
        }
        let view = self.capture.targets[name].texture.create_view(&wgpu::TextureViewDescriptor::default());

        // The plane's cursor is not in the frame; this copy draws it as the HUD quad instead.
        let gpu = &mut self.wgpu_state;
        let cursor = gpu.cursor_plane_draw.clone().or_else(|| gpu.cursor_draw.clone());
        let shown = std::mem::replace(&mut gpu.cursor_draw, cursor);
        self.draw_output(index, &view);
        let gpu = &mut self.wgpu_state;
        gpu.cursor_draw = shown;
        let target = &self.capture.targets[name];

        let mut encoder =
            gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("capture copy") });
        target.readback.copy_from(&mut encoder, &target.texture);
        gpu.queue.submit(std::iter::once(encoder.finish()));
        let mapped: Mapped = Arc::new(Mutex::new(None));
        let slot = mapped.clone();
        target.readback.map(move |result| {
            if let Ok(mut slot) = slot.lock() {
                *slot = Some(result.map_err(|e| e.to_string()));
            }
        });
        Some(mapped)
    }

    /// Every frame: hands the mapped readbacks to a writer thread, without waiting on the GPU.
    pub fn poll_capture(&mut self) {
        self.deliver_pictures();
        let Some(flight) = self.capture.in_flight.as_ref() else { return };
        let _ = self.wgpu_state.device.poll(wgpu::PollType::Poll);
        let states: Vec<Option<Result<(), String>>> =
            flight.shots.iter().map(|(_, m)| m.lock().ok().and_then(|m| m.clone())).collect();
        let all_mapped = states.iter().all(Option::is_some);
        let timed_out = !all_mapped && flight.started.elapsed() > READBACK_TIMEOUT;
        if !all_mapped && !timed_out {
            return;
        }
        let flight = self.capture.in_flight.take().unwrap();
        let fail = |state: &mut Self, why: String| {
            for request in &flight.requests {
                state.capture_finished(Outcome { kind: request.kind, result: Err(why.clone()) });
            }
        };
        if flight.shots.is_empty() {
            return fail(self, "no output to capture".into());
        }
        let mut frames = Vec::new();
        for ((name, _), mapped) in flight.shots.iter().zip(states) {
            let why = match mapped {
                Some(Ok(())) => None,
                Some(Err(why)) => Some(format!("GPU readback failed: {why}")),
                // Dropped with its map still pending; the next capture makes a fresh one.
                None => Some(format!("GPU readback not ready after {READBACK_TIMEOUT:?}")),
            };
            if let Some(why) = why {
                self.capture.targets.remove(name);
                return fail(self, why);
            }
            let readback = &self.capture.targets[name].readback;
            let padded = match readback.take_padded() {
                Ok(padded) => padded,
                Err(why) => return fail(self, why),
            };
            frames.push(Padded {
                output: name.clone(),
                padded,
                width: readback.width,
                height: readback.height,
                padded_row: readback.padded_row,
                format: readback.format,
            });
        }
        let job = Job { requests: flight.requests.clone(), frames, stamp: flight.stamp.clone(), scene: flight.scene.clone() };
        let Some(done) = self.capture.done.clone() else { return fail(self, "no capture channel".into()) };
        let spawned = std::thread::Builder::new().name("spatil-capture".into()).spawn(move || job.run(done));
        if let Err(err) = spawned {
            fail(self, format!("cannot start the writer thread: {err}"));
        }
    }

    fn capture_finished(&mut self, outcome: Outcome) {
        let kind = outcome.kind;
        let data = match &outcome.result {
            Ok(path) => {
                let path = path.display().to_string();
                tracing::info!("{}: {path}", kind.saved());
                self.post_own_notice(kind.saved(), &path);
                serde_json::json!({ "path": path })
            }
            Err(why) => {
                tracing::warn!("{} failed: {why}", kind.command());
                self.post_own_notice("Capture failed", why);
                serde_json::json!({ "error": why })
            }
        };
        self.broadcast_event(&spatil_ipc::SpatilEvent::with_data(kind.command(), data));
    }

    /// What a bug bundle's scene.json holds.
    pub fn bundle_report(&self) -> serde_json::Value {
        let backend = match crate::backend::select() {
            crate::backend::Backend::Winit => "nested",
            crate::backend::Backend::Drm => "drm",
        };
        serde_json::json!({
            "scene": self.scene_report(),
            "orb": self.orb_report(),
            "input_devices": self.input_devices_report(),
            "borrowed": self.borrowed_report(),
            "switch": self.switch_report(),
            "gesture": self.gesture_report(),
            "touch": self.touch_report(),
            "level": self.familiar.level_report(),
            "build": { "commit": env!("SPATIL_GIT_COMMIT"), "version": env!("CARGO_PKG_VERSION") },
            "backend": backend,
            "output": self.outputs.primary().map(|o| o.info.report()),
            "outputs": self.outputs_report(),
            "adapter": self.wgpu_state.adapter_name,
            "config_path": spatil_config::SpatilConfig::config_path(),
        })
    }
}

#[cfg(test)]
#[path = "tests/capture.rs"]
mod tests;
