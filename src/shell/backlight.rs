//! The panel backlight: sysfs reads and logind `SetBrightness` on one coalescing worker.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, Sender, channel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::state::SpatilState;

const CLASS: &str = "/sys/class/backlight";
const READ_EVERY: Duration = Duration::from_secs(1);
/// Media-key step, as a fraction of `max_brightness`.
pub const KEY_STEP: f32 = 0.05;

/// What the worker owes: the newest write (older ones are dropped) and whether a read is wanted.
#[derive(Debug, Default, PartialEq)]
pub struct Pending {
    write: Option<u32>,
    /// Key presses not yet applied: net steps up (negative is down), taken from a fresh read.
    steps: i32,
    read: bool,
    generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Write(u32),
    /// Read the level, move it by these key steps, write it back, report it at this generation.
    Step(i32, u64),
    /// Every write up to this generation has been sent.
    Read(u64),
}

impl Pending {
    pub fn set(&mut self, raw: u32, generation: u64) {
        self.write = Some(raw);
        self.steps = 0;
        self.generation = generation;
    }

    /// A key press; onto a queued drag value when there is one, else from the hardware's level.
    pub fn step(&mut self, up: bool, max: u32, generation: u64) {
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
struct Level {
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
    polling: bool,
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

    pub fn request_read(&self) {
        if let Some(slot) = &self.worker {
            slot.pending.lock().unwrap_or_else(|e| e.into_inner()).request_read();
            slot.wake.notify_one();
        }
    }

    pub fn is_live(&self) -> bool {
        self.worker.is_some()
    }

    fn apply(&mut self, level: Level) {
        // A read that overtook a newer drag would snap the knob back for a second.
        if level.generation == self.generation {
            self.current = level.raw.min(self.max);
        }
    }

    /// Starts `spatil-backlight`: one thread, so at most one SetBrightness is ever in flight.
    pub fn start(&mut self, loop_handle: &LoopHandle<'static, SpatilState>) {
        let (tx, rx) = channel::<Level>();
        let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
            if let Event::Msg(level) = event
                && let Some(backlight) = state.backlight.as_mut()
            {
                backlight.apply(level);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("could not insert the backlight event source: {err}");
            return;
        }
        let slot = Arc::new(Slot::default());
        let (worker_slot, name, path, max) = (slot.clone(), self.name.clone(), self.dir.join("brightness"), self.max);
        let spawned = std::thread::Builder::new()
            .name("spatil-backlight".into())
            .spawn(move || run(&worker_slot, &name, &path, max, &tx));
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

impl SpatilState {
    /// Card open: read the level now, then every second while the card stays open.
    pub fn on_card_opened(&mut self) {
        if self.fixture.is_some() {
            return;
        }
        let Some(backlight) = self.backlight.as_mut().filter(|b| b.is_live()) else { return };
        backlight.request_read();
        if backlight.polling {
            return;
        }
        let timer = Timer::from_duration(READ_EVERY);
        let inserted = self.loop_handle.insert_source(timer, |_, _, state: &mut SpatilState| {
            let open = state.orb_expanded();
            let Some(backlight) = state.backlight.as_mut() else { return TimeoutAction::Drop };
            if open {
                backlight.request_read();
                TimeoutAction::ToDuration(READ_EVERY)
            } else {
                backlight.polling = false;
                TimeoutAction::Drop
            }
        });
        match inserted {
            Ok(_) => backlight.polling = true,
            Err(err) => tracing::warn!("could not start the backlight read timer: {err}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_coalesce_to_the_newest_write_before_any_read() {
        let mut p = Pending::default();
        p.request_read();
        p.set(10, 1);
        p.set(20, 2);
        p.set(30, 3);
        assert_eq!(p.take(), Some(Job::Write(30)));
        assert_eq!(p.take(), Some(Job::Read(3)));
        assert_eq!(p.take(), None);
        p.request_read();
        p.request_read();
        assert_eq!(p.take(), Some(Job::Read(3)));
        assert_eq!(p.take(), None);
    }

    #[test]
    fn a_read_older_than_the_last_drag_is_ignored() {
        let class = std::env::temp_dir().join(format!("spatil-bl-apply-{}", std::process::id()));
        let dev = class.join("acpi_video0");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("max_brightness"), "100\n").unwrap();
        std::fs::write(dev.join("brightness"), "40\n").unwrap();
        let mut b = Backlight::probe_in(&class).unwrap();
        b.set_raw(70);
        b.set_raw(80);
        b.apply(Level { raw: 70, generation: 1 });
        assert_eq!(b.current, 80);
        b.apply(Level { raw: 55, generation: 2 });
        assert_eq!(b.current, 55);
        std::fs::remove_dir_all(&class).unwrap();
    }

    #[test]
    fn key_presses_step_from_a_fresh_read_or_onto_a_queued_drag() {
        let mut p = Pending::default();
        p.step(true, 100, 1);
        p.step(true, 100, 2);
        p.step(false, 100, 3);
        p.request_read();
        assert_eq!(p.take(), Some(Job::Step(1, 3)), "net steps, read folded in");
        assert_eq!(p.take(), None);
        p.set(50, 4);
        p.step(true, 100, 5);
        assert_eq!(p.take(), Some(Job::Write(55)));
        assert_eq!(steps_from(40, 100, 2), 50);
        assert_eq!(steps_from(3, 100, -3), 1);
    }

    #[test]
    fn key_steps_are_five_percent_and_clamp() {
        assert_eq!(step(9600, 19200, true), 10560);
        assert_eq!(step(19000, 19200, true), 19200);
        assert_eq!(step(19200, 19200, true), 19200);
        assert_eq!(step(1000, 19200, false), 192, "down stops at 1%");
        assert_eq!(step(500, 1000, false), 450);
        assert_eq!(step(3, 7, false), 2, "a tiny range still moves one unit");
        assert_eq!(step(1, 7, false), 1);
        assert_eq!(step(0, 7, true), 1);
    }

    fn fake_device(root: &Path, device: &str, name: &str, kind: &str) {
        let dir = root.join("devices").join(device).join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("type"), format!("{kind}\n")).unwrap();
        std::fs::write(dir.join("max_brightness"), "19200\n").unwrap();
        std::fs::write(dir.join("brightness"), "9600\n").unwrap();
        let class = root.join("class/backlight");
        std::fs::create_dir_all(&class).unwrap();
        std::os::unix::fs::symlink(&dir, class.join(name)).unwrap();
    }

    #[test]
    fn the_internal_panel_is_told_apart_on_a_fake_sysfs() {
        let root = std::env::temp_dir().join(format!("spatil-bl-sysfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        fake_device(&root, "pci0000:00/0000:00:02.0/drm/card1/card1-eDP-1", "intel_backlight", "raw");
        fake_device(&root, "pci0000:00/0000:00:01.0/drm/card0/card0-LVDS-1", "radeon_bl0", "raw");
        fake_device(&root, "platform/dsi/drm/card2/card2-DSI-1", "panel_bl", "raw");
        fake_device(&root, "pci0000:00/0000:00:02.0/backlight", "acpi_video0", "firmware");
        fake_device(&root, "pci0000:00/0000:01:00.0/drm/card0/card0-HDMI-A-1", "hdmi_bl", "raw");
        fake_device(&root, "pci0000:00/0000:01:00.0/i2c-5/5-0037", "ddcci5", "raw");
        fake_device(&root, "virtual", "odd_bl", "unknown");
        let class = root.join("class/backlight");
        for (name, internal) in [
            ("intel_backlight", true),
            ("radeon_bl0", true),
            ("panel_bl", true),
            ("acpi_video0", true),
            ("hdmi_bl", false),
            ("ddcci5", false),
            ("odd_bl", false),
        ] {
            assert_eq!(is_internal(&class, name), internal, "{name}");
        }
        let probed = Backlight::probe_in(&class).unwrap();
        assert_eq!((probed.name.as_str(), probed.max, probed.current), ("acpi_video0", 19200, 9600), "internal, then firmware");
        assert_eq!(probed.label(), "Built-in");
        std::fs::remove_dir_all(&root).unwrap();
        fake_device(&root, "pci0000:00/0000:01:00.0/i2c-5/5-0037", "ddcci5", "raw");
        fake_device(&root, "pci0000:00/0000:00:02.0/drm/card1/card1-eDP-1", "intel_backlight", "raw");
        let probed = Backlight::probe_in(&root.join("class/backlight")).unwrap();
        assert_eq!(probed.name, "intel_backlight", "an external DDC/CI monitor that sorts first loses");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn connector_directories_parse() {
        assert_eq!(connector_kind("card1-eDP-1").as_deref(), Some("eDP"));
        assert_eq!(connector_kind("card0-HDMI-A-1").as_deref(), Some("HDMI-A"));
        assert_eq!(connector_kind("backlight"), None);
        assert_eq!(connector_kind("card1"), None);
    }
}
