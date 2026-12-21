//! External monitors' brightness over DDC/CI (VCP 0x10) on one coalescing worker.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use calloop::channel::Sender;
use ddc::{Ddc as _, Edid as _};

use crate::backlight::{Job, Pending, steps_from};

pub const VCP_BRIGHTNESS: u8 = 0x10;
/// A monitor needs about this long between two writes; drags in between coalesce.
pub const WRITE_GAP: Duration = Duration::from_millis(50);
const DRM: &str = "/sys/class/drm";
const I2C: &str = "/sys/bus/i2c/devices";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DdcEvent {
    /// A monitor's first answer: (current, max), or `None` when it doesn't answer DDC.
    Probed { name: String, level: Option<(u32, u32)> },
    Level { name: String, raw: u32, generation: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Waiting,
    Silent,
    Answers { current: u32, max: u32 },
}

#[derive(Debug)]
pub struct Monitor {
    /// The connector on this machine whose bus is used (the output's own name on DRM).
    pub connector: String,
    pub probe: Probe,
    generation: u64,
}

impl Monitor {
    pub fn level(&self) -> Option<f32> {
        match self.probe {
            Probe::Answers { current, max } if max > 0 => Some(current as f32 / max as f32),
            _ => None,
        }
    }
}

/// What the worker owes, per output; a monitor isn't written again before its `ready` time.
#[derive(Debug, Default)]
pub struct Jobs {
    probes: Vec<(String, String)>,
    forget: Vec<String>,
    pending: Vec<(String, Pending, Instant)>,
    stop: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Work {
    Probe(String, String),
    Forget(String),
    Job(String, Job),
    /// Nothing until this time, when a held-back monitor may be written again.
    Until(Instant),
    Idle,
    Stop,
}

impl Jobs {
    fn pending_mut(&mut self, name: &str) -> Option<&mut Pending> {
        self.pending.iter_mut().find(|(n, ..)| n == name).map(|(_, p, _)| p)
    }

    /// Probes and forgets first; then the first monitor that is ready, moved to the back so
    /// one busy monitor can't starve another.
    pub fn next(&mut self, now: Instant) -> Work {
        if self.stop {
            return Work::Stop;
        }
        if let Some((name, connector)) = self.probes.pop() {
            return Work::Probe(name, connector);
        }
        if let Some(name) = self.forget.pop() {
            return Work::Forget(name);
        }
        let mut soonest: Option<Instant> = None;
        for i in 0..self.pending.len() {
            let (_, pending, ready) = &mut self.pending[i];
            if pending.waiting() && *ready > now {
                soonest = Some(soonest.map_or(*ready, |s| s.min(*ready)));
                continue;
            }
            if let Some(job) = pending.take() {
                let name = self.pending[i].0.clone();
                let entry = self.pending.remove(i);
                self.pending.push(entry);
                return Work::Job(name, job);
            }
        }
        soonest.map_or(Work::Idle, Work::Until)
    }

    /// A write was sent to `name`: hold it back for the gap.
    pub fn written(&mut self, name: &str, at: Instant) {
        if let Some((.., ready)) = self.pending.iter_mut().find(|(n, ..)| n == name) {
            *ready = at + WRITE_GAP;
        }
    }
}

#[derive(Default)]
struct Shared {
    jobs: Mutex<Jobs>,
    wake: Condvar,
}

/// The external monitors whose brightness Spatil drives, by output name.
pub struct DdcMonitors {
    shared: Arc<Shared>,
    pub monitors: HashMap<String, Monitor>,
}

impl std::fmt::Debug for DdcMonitors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DdcMonitors").field("monitors", &self.monitors).finish()
    }
}

impl Drop for DdcMonitors {
    fn drop(&mut self) {
        self.with_jobs(|jobs| jobs.stop = true);
    }
}

impl DdcMonitors {
    /// Starts `spatil-ddc`: one thread for every monitor, so no bus sees two commands at once.
    pub fn start(events: Sender<DdcEvent>) -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        let spawned = std::thread::Builder::new().name("spatil-ddc".into()).spawn(move || run(&worker, &events));
        match spawned {
            Ok(_) => Some(Self { shared, monitors: HashMap::new() }),
            Err(err) => {
                tracing::warn!("could not start the DDC thread: {err}");
                None
            }
        }
    }

    fn with_jobs(&self, change: impl FnOnce(&mut Jobs)) {
        change(&mut self.shared.jobs.lock().unwrap_or_else(|e| e.into_inner()));
        self.shared.wake.notify_one();
    }

    /// The outputs to drive, each with the connector whose bus it uses: new ones are probed,
    /// gone ones forgotten.
    pub fn sync(&mut self, outputs: &[(String, String)]) {
        let gone: Vec<String> = self
            .monitors
            .iter()
            .filter(|(name, m)| !outputs.iter().any(|(n, c)| n == *name && *c == m.connector))
            .map(|(name, _)| name.clone())
            .collect();
        let new: Vec<(String, String)> = outputs.iter().filter(|(n, _)| !self.monitors.contains_key(n) || gone.contains(n)).cloned().collect();
        if gone.is_empty() && new.is_empty() {
            return;
        }
        for name in &gone {
            self.monitors.remove(name);
        }
        for (name, connector) in &new {
            self.monitors.insert(name.clone(), Monitor { connector: connector.clone(), probe: Probe::Waiting, generation: 0 });
        }
        self.with_jobs(|jobs| {
            for name in gone {
                jobs.pending.retain(|(n, ..)| *n != name);
                jobs.forget.push(name);
            }
            for (name, connector) in new {
                jobs.pending.push((name.clone(), Pending::default(), Instant::now()));
                jobs.probes.push((name, connector));
            }
        });
    }

    pub fn monitor(&self, name: &str) -> Option<&Monitor> {
        self.monitors.get(name)
    }

    pub fn level(&self, name: &str) -> Option<f32> {
        self.monitors.get(name).and_then(Monitor::level)
    }

    /// Shown at once; the worker writes the newest value once the monitor is ready.
    pub fn set(&mut self, name: &str, value: f32) -> bool {
        let Some(m) = self.monitors.get_mut(name) else { return false };
        let Probe::Answers { current, max } = &mut m.probe else { return false };
        *current = (value.clamp(0.0, 1.0) * *max as f32).round() as u32;
        m.generation += 1;
        let (raw, generation) = (*current, m.generation);
        self.with_jobs(|jobs| {
            if let Some(p) = jobs.pending_mut(name) {
                p.set(raw, generation);
            }
        });
        true
    }

    /// A brightness key: one step from the monitor's own level, read fresh by the worker.
    pub fn step(&mut self, name: &str, up: bool) -> bool {
        let Some(m) = self.monitors.get_mut(name) else { return false };
        let Probe::Answers { current, max } = &mut m.probe else { return false };
        *current = crate::backlight::step(*current, *max, up);
        m.generation += 1;
        let (max, generation) = (*max, m.generation);
        self.with_jobs(|jobs| {
            if let Some(p) = jobs.pending_mut(name) {
                p.step(up, max, generation);
            }
        });
        true
    }

    pub fn apply(&mut self, event: DdcEvent) -> bool {
        match event {
            DdcEvent::Probed { name, level } => {
                let Some(m) = self.monitors.get_mut(&name) else { return false };
                m.probe = match level {
                    Some((current, max)) => Probe::Answers { current: current.min(max), max },
                    None => Probe::Silent,
                };
                true
            }
            DdcEvent::Level { name, raw, generation } => {
                if let Some(m) = self.monitors.get_mut(&name)
                    && m.generation == generation
                    && let Probe::Answers { current, max } = &mut m.probe
                {
                    *current = raw.min(*max);
                }
                false
            }
        }
    }
}

/// `/dev/i2c-N` for an adapter directory named `i2c-N`.
fn dev_of(adapter: &Path) -> Option<PathBuf> {
    let name = adapter.file_name()?.to_str()?;
    name.strip_prefix("i2c-")?.parse::<u32>().ok()?;
    Some(Path::new("/dev").join(name))
}

/// The connector's sysfs directory: `card<N>-<connector>`.
fn connector_dir(drm: &Path, connector: &str) -> Option<PathBuf> {
    std::fs::read_dir(drm).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("card"))
            .and_then(|rest| rest.split_once('-'))
            .is_some_and(|(index, name)| index.parse::<u32>().is_ok() && name == connector)
    })
}

/// Where to look for a connector's monitor: its own DDC link (HDMI, DVI and DP's AUX), or,
/// for an MST connector that has none, every adapter on the same GPU, each to be checked
/// against the connector's EDID.
#[derive(Debug, PartialEq, Eq)]
pub enum Buses {
    Own(PathBuf),
    Match { candidates: Vec<PathBuf>, edid: Vec<u8> },
}

pub fn buses_for(drm: &Path, i2c: &Path, connector: &str) -> Option<Buses> {
    let dir = connector_dir(drm, connector)?;
    if let Ok(link) = std::fs::read_link(dir.join("ddc"))
        && let Some(dev) = dev_of(&link)
    {
        return Some(Buses::Own(dev));
    }
    let edid = std::fs::read(dir.join("edid")).ok().filter(|e| e.len() >= 128)?;
    let card = dir.file_name()?.to_str()?.split_once('-')?.0.to_string();
    let gpu = std::fs::canonicalize(drm.join(card).join("device")).ok()?;
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(i2c)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| std::fs::canonicalize(p).ok().and_then(|real| real.parent().map(|d| d.starts_with(&gpu))).unwrap_or(false))
        .filter_map(|p| dev_of(&p))
        .collect();
    candidates.sort();
    Some(Buses::Match { candidates, edid })
}

/// The base block's vendor, product and serial (bytes 8..18), which tell two monitors apart.
pub fn same_monitor(a: &[u8], b: &[u8]) -> bool {
    a.len() >= 18 && b.len() >= 18 && a[..8] == [0, 255, 255, 255, 255, 255, 255, 0] && a[8..18] == b[8..18]
}

type Device = ddc_i2c::I2cDeviceDdc;

fn open(connector: &str) -> Option<Device> {
    let buses = buses_for(Path::new(DRM), Path::new(I2C), connector)?;
    match buses {
        Buses::Own(dev) => ddc_i2c::from_i2c_device(&dev).inspect_err(|err| tracing::debug!("ddc: {}: {err}", dev.display())).ok(),
        Buses::Match { candidates, edid } => candidates.into_iter().find_map(|dev| {
            let mut device = ddc_i2c::from_i2c_device(&dev).ok()?;
            let mut block = [0u8; 128];
            let read = device.read_edid(0, &mut block).ok()?;
            same_monitor(&block[..read], &edid).then_some(device)
        }),
    }
}

fn read(device: &mut Device) -> Option<(u32, u32)> {
    let value = device.get_vcp_feature(VCP_BRIGHTNESS).inspect_err(|err| tracing::debug!("ddc read: {err}")).ok()?;
    (value.maximum() > 0).then(|| (value.value() as u32, value.maximum() as u32))
}

fn write(device: &mut Device, raw: u32) {
    if let Err(err) = device.set_vcp_feature(VCP_BRIGHTNESS, raw.min(u16::MAX as u32) as u16) {
        tracing::warn!("ddc write failed: {err}");
    }
}

fn run(shared: &Shared, events: &Sender<DdcEvent>) {
    let mut devices: HashMap<String, (Device, u32)> = HashMap::new();
    loop {
        let work = {
            let mut jobs = shared.jobs.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                match jobs.next(Instant::now()) {
                    Work::Idle => jobs = shared.wake.wait(jobs).unwrap_or_else(|e| e.into_inner()),
                    Work::Until(at) => {
                        let wait = at.saturating_duration_since(Instant::now());
                        jobs = shared.wake.wait_timeout(jobs, wait).unwrap_or_else(|e| e.into_inner()).0;
                    }
                    work => break work,
                }
            }
        };
        let sent = match work {
            Work::Stop => return,
            Work::Idle | Work::Until(_) => continue,
            Work::Forget(name) => {
                devices.remove(&name);
                continue;
            }
            Work::Probe(name, connector) => {
                let found = open(&connector).and_then(|mut device| read(&mut device).map(|level| (device, level)));
                let level = found.map(|(device, level)| {
                    devices.insert(name.clone(), (device, level.1));
                    level
                });
                tracing::info!("ddc: {name} ({connector}) {}", if level.is_some() { "answers" } else { "doesn't answer" });
                events.send(DdcEvent::Probed { name, level }).map(|_| None)
            }
            Work::Job(name, job) => {
                let Some((device, max)) = devices.get_mut(&name) else { continue };
                let max = *max;
                match job {
                    Job::Write(raw) => {
                        write(device, raw);
                        Ok(Some(name))
                    }
                    Job::Step(steps, generation) => {
                        let Some((current, _)) = read(device) else { continue };
                        let raw = steps_from(current, max, steps);
                        write(device, raw);
                        events.send(DdcEvent::Level { name: name.clone(), raw, generation }).map(|_| Some(name))
                    }
                    Job::Ease(raw, _, generation) => {
                        write(device, raw);
                        events.send(DdcEvent::Level { name: name.clone(), raw, generation }).map(|_| Some(name))
                    }
                    Job::Read(generation) => match read(device) {
                        Some((raw, _)) => events.send(DdcEvent::Level { name, raw, generation }).map(|_| None),
                        None => continue,
                    },
                }
            }
        };
        match sent {
            Err(_) => return,
            Ok(Some(name)) => shared.jobs.lock().unwrap_or_else(|e| e.into_inner()).written(&name, Instant::now()),
            Ok(None) => {}
        }
    }
}

#[cfg(test)]
#[path = "tests/ddc.rs"]
mod tests;
