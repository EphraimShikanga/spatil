//! The panel backlight: sysfs reads and logind `SetBrightness` on one coalescing worker.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use calloop::channel::Sender;

const CLASS: &str = "/sys/class/backlight";
/// Media-key step, as a fraction of `max_brightness`.
pub const KEY_STEP: f32 = 0.05;

/// What the worker owes: the newest write (older ones are dropped) and whether a read is wanted.
#[derive(Debug, Default, PartialEq)]
pub struct Pending {
    write: Option<u32>,
    /// Key presses not yet applied: net steps up (negative is down), taken from a fresh read.
    steps: i32,
    /// An eased move to this level over this many ms (the idle dim).
    ease: Option<(u32, u32)>,
    read: bool,
    generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Write(u32),
    /// Read the level, move it by these key steps, write it back, report it at this generation.
    Step(i32, u64),
    /// From the hardware's level to this one over this many ms, given up for any newer job.
    Ease(u32, u32, u64),
    /// Every write up to this generation has been sent.
    Read(u64),
}

impl Pending {
    pub fn set(&mut self, raw: u32, generation: u64) {
        self.write = Some(raw);
        self.steps = 0;
        self.ease = None;
        self.generation = generation;
    }

    pub fn ease(&mut self, raw: u32, ms: u32, generation: u64) {
        self.write = None;
        self.steps = 0;
        self.ease = Some((raw, ms));
        self.generation = generation;
    }

    /// Something newer than a running ease is waiting.
    pub fn waiting(&self) -> bool {
        self.write.is_some() || self.steps != 0 || self.ease.is_some()
    }

    /// A key press; onto a queued drag value when there is one, else from the hardware's level.
    pub fn step(&mut self, up: bool, max: u32, generation: u64) {
        if let Some((raw, _)) = self.ease.take() {
            self.write = Some(raw);
        }
        match self.write.as_mut() {
            Some(raw) => *raw = step(*raw, max, up),
            None => self.steps += if up { 1 } else { -1 },
        }
        self.generation = generation;
    }

    pub fn request_read(&mut self) {
        self.read = true;
    }

    /// Writes go first, so a read never reports a level older than a queued write.
    pub fn take(&mut self) -> Option<Job> {
        if let Some(raw) = self.write.take() {
            return Some(Job::Write(raw));
        }
        if let Some((raw, ms)) = self.ease.take() {
            self.read = false;
            return Some(Job::Ease(raw, ms, self.generation));
        }
        let steps = std::mem::take(&mut self.steps);
        if steps != 0 {
            self.read = false;
            return Some(Job::Step(steps, self.generation));
        }
        if std::mem::take(&mut self.read) {
            return Some(Job::Read(self.generation));
        }
        None
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Level {
    raw: u32,
    generation: u64,
}

#[derive(Default)]
struct Slot {
    pending: Mutex<Pending>,
    wake: Condvar,
}

/// The preferred backlight in `/sys/class/backlight`, set through logind so no root is needed.
pub struct Backlight {
    pub name: String,
    dir: PathBuf,
    pub max: u32,
    pub current: u32,
    /// Belongs to the laptop's own panel (`is_internal`).
    pub internal: bool,
    generation: u64,
    worker: Option<Arc<Slot>>,
    pub polling: bool,
}

impl std::fmt::Debug for Backlight {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backlight")
            .field("name", &self.name)
            .field("max", &self.max)
            .field("current", &self.current)
            .field("internal", &self.internal)
            .finish()
    }
}

fn read_u32(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Internal when the device hangs off an eDP/LVDS/DSI connector; with no connector parent, when
/// its `type` is raw, firmware or platform (ACPI and vendor drivers), unless it is a DDC/CI one.
pub fn is_internal(class: &Path, name: &str) -> bool {
    let link = class.join(name);
    let connector = std::fs::canonicalize(&link)
        .ok()
        .and_then(|p| p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().to_string()))
        .and_then(|parent| connector_kind(&parent));
    if let Some(kind) = connector {
        return ["eDP", "LVDS", "DSI"].iter().any(|k| kind.starts_with(k));
    }
    if name.starts_with("ddcci") {
        return false;
    }
    let kind = std::fs::read_to_string(link.join("type")).unwrap_or_default();
    matches!(kind.trim(), "raw" | "firmware" | "platform")
}

/// `card1-eDP-1` → `eDP`: a DRM connector directory's type.
fn connector_kind(dir: &str) -> Option<String> {
    let rest = dir.strip_prefix("card")?;
    let (index, rest) = rest.split_once('-')?;
    index.parse::<u32>().ok()?;
    let (kind, number) = rest.rsplit_once('-')?;
    number.parse::<u32>().ok()?;
    Some(kind.to_string())
}

/// One media-key step up or down from `current`; down stops at 1% so the panel stays lit.
pub fn step(current: u32, max: u32, up: bool) -> u32 {
    let delta = ((max as f32 * KEY_STEP).round() as u32).max(1);
    if up {
        current.saturating_add(delta).min(max)
    } else {
        current.saturating_sub(delta).max((max / 100).max(1)).min(max)
    }
}

impl Backlight {
    pub fn probe() -> Option<Self> {
        Self::probe_in(Path::new(CLASS))
    }

    /// The internal panel first, then by `type` in the kernel's preference order (firmware,
    /// platform, raw), then by name.
    pub fn probe_in(class: &Path) -> Option<Self> {
        let rank = |name: &str| match std::fs::read_to_string(class.join(name).join("type")).unwrap_or_default().trim() {
            "firmware" => 0,
            "platform" => 1,
            "raw" => 2,
            _ => 3,
        };
        let mut found: Vec<(bool, u8, String, u32)> = std::fs::read_dir(class)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter_map(|name| {
                let max = read_u32(&class.join(&name).join("max_brightness")).filter(|m| *m > 0)?;
                Some((is_internal(class, &name), rank(&name), name, max))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let (internal, _, name, max) = found.into_iter().next()?;
        let dir = class.join(&name);
        let current = read_u32(&dir.join("brightness")).unwrap_or(max).min(max);
        Some(Self { name, dir, max, current, internal, generation: 0, worker: None, polling: false })
    }

    pub fn level(&self) -> f32 {
        self.current as f32 / self.max as f32
    }

    /// The brightness row's link label.
    pub fn label(&self) -> &'static str {
        if self.internal { "Built-in" } else { "Display" }
    }

    pub fn set(&mut self, value: f32) {
        self.set_raw((value.clamp(0.0, 1.0) * self.max as f32).round() as u32);
    }

    /// Shown at once from the last known level; the worker steps from a fresh read and reports
    /// the real result, so a change made while the card was closed is not overwritten.
    pub fn step(&mut self, up: bool) {
        self.current = step(self.current, self.max, up);
        self.generation += 1;
        if let Some(slot) = &self.worker {
            slot.pending.lock().unwrap_or_else(|e| e.into_inner()).step(up, self.max, self.generation);
            slot.wake.notify_one();
        }
    }

    fn set_raw(&mut self, raw: u32) {
        self.current = raw.min(self.max);
        self.generation += 1;
        if let Some(slot) = &self.worker {
            slot.pending.lock().unwrap_or_else(|e| e.into_inner()).set(self.current, self.generation);
            slot.wake.notify_one();
        }
    }

    /// Eases to `raw` over `ms`, shown at once like `set`.
    pub fn ease_to_raw(&mut self, raw: u32, ms: u32) {
        self.current = raw.min(self.max);
        self.generation += 1;
        if let Some(slot) = &self.worker {
            slot.pending.lock().unwrap_or_else(|e| e.into_inner()).ease(self.current, ms, self.generation);
            slot.wake.notify_one();
        }
    }

    pub fn request_read(&self) {
        if let Some(slot) = &self.worker {
            slot.pending.lock().unwrap_or_else(|e| e.into_inner()).request_read();
            slot.wake.notify_one();
        }
    }

    pub fn is_live(&self) -> bool {
        self.worker.is_some()
    }

    /// True: it is another level than before.
    pub fn apply(&mut self, level: Level) -> bool {
        // A read that overtook a newer drag would snap the knob back for a second.
        if level.generation != self.generation {
            return false;
        }
        let before = std::mem::replace(&mut self.current, level.raw.min(self.max));
        before != self.current
    }

    /// Starts `spatil-backlight`: one thread, so at most one SetBrightness is ever in flight.
    pub fn start(&mut self, events: Sender<Level>) {
        let slot = Arc::new(Slot::default());
        let (worker_slot, name, path, max) = (slot.clone(), self.name.clone(), self.dir.join("brightness"), self.max);
        let spawned = std::thread::Builder::new()
            .name("spatil-backlight".into())
            .spawn(move || run(&worker_slot, &name, &path, max, &events));
        match spawned {
            Ok(_) => self.worker = Some(slot),
            Err(err) => tracing::warn!("could not start the backlight thread: {err}"),
        }
    }
}

fn set_brightness(connection: &mut Option<zbus::Connection>, name: &str, raw: u32) {
    if connection.is_none() {
        *connection = pollster::block_on(zbus::Connection::system())
            .inspect_err(|err| tracing::warn!("backlight: no system bus: {err}"))
            .ok();
    }
    let Some(conn) = connection.as_ref() else { return };
    let reply = pollster::block_on(conn.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &("backlight", name, raw),
    ));
    if let Err(err) = reply {
        tracing::warn!("logind SetBrightness failed: {err}");
    }
}

/// Writes per eased move; at about 60 Hz over the idle dim's quarter second.
pub const EASE_STEPS: u32 = 15;
/// The idle dim's ease.
pub const EASE_MS: u32 = 250;

/// The level `t` (0..1) of the way from `from` to `to`, eased out (cubic).
pub fn ease_at(from: u32, to: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - t).powi(3);
    (from as f32 + (to as f32 - from as f32) * e).round() as u32
}

/// Applies `steps` key presses to `current`.
pub fn steps_from(current: u32, max: u32, steps: i32) -> u32 {
    (0..steps.unsigned_abs()).fold(current.min(max), |raw, _| step(raw, max, steps > 0))
}

fn run(slot: &Slot, name: &str, path: &Path, max: u32, tx: &Sender<Level>) {
    let mut connection: Option<zbus::Connection> = None;
    loop {
        let job = {
            let mut pending = slot.pending.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(job) = pending.take() {
                    break job;
                }
                pending = slot.wake.wait(pending).unwrap_or_else(|e| e.into_inner());
            }
        };
        match job {
            Job::Write(raw) => set_brightness(&mut connection, name, raw),
            Job::Step(steps, generation) => {
                let Some(current) = read_u32(path) else { continue };
                let raw = steps_from(current, max, steps);
                set_brightness(&mut connection, name, raw);
                if tx.send(Level { raw, generation }).is_err() {
                    return;
                }
            }
            Job::Ease(target, ms, generation) => {
                let Some(from) = read_u32(path) else { continue };
                let mut raw = from;
                let steps = EASE_STEPS.max(1);
                for i in 1..=steps {
                    if slot.pending.lock().unwrap_or_else(|e| e.into_inner()).waiting() {
                        break;
                    }
                    raw = ease_at(from, target, i as f32 / steps as f32);
                    set_brightness(&mut connection, name, raw);
                    std::thread::sleep(std::time::Duration::from_millis((ms / steps) as u64));
                }
                if tx.send(Level { raw, generation }).is_err() {
                    return;
                }
            }
            Job::Read(generation) => {
                if let Some(raw) = read_u32(path)
                    && tx.send(Level { raw, generation }).is_err()
                {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/backlight.rs"]
mod tests;
