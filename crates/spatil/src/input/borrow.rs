//! Nested only: real touchpads, touchscreens, switches and power buttons through a libinput path context.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use smithay::backend::input::InputEvent;
use smithay::backend::libinput::LibinputInputBackend;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::reexports::input::event::{DeviceEvent, EventTrait};
use smithay::reexports::input::{Device, Event as LiEvent, Libinput, LibinputInterface};

use crate::services::logind::LogindRequest;
use crate::state::SpatilState;

pub const RELEASE_CHORD: &str = "Super+Alt+F6";
pub const ENV: &str = "SPATIL_NESTED_DEVICES";

/// `_IOW('E', 0x90, int)`.
const EVIOCGRAB: libc::c_ulong = 0x4004_4590;
const KEY_POWER: u32 = 116;
const SW_LID: u32 = 0;
const SW_TABLET_MODE: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Touchpad,
    Touchscreen,
    Switches,
    PowerButton,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Touchpad => "touchpad",
            Self::Touchscreen => "touchscreen",
            Self::Switches => "switches",
            Self::PowerButton => "power_button",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim() {
            "touchpad" => Self::Touchpad,
            "touchscreen" => Self::Touchscreen,
            "switches" => Self::Switches,
            "power_button" => Self::PowerButton,
            _ => return None,
        })
    }

    /// Taken from the host while Spatil has focus; switches and power buttons never are, so
    /// logind keeps seeing them.
    pub fn grabbed(self) -> bool {
        matches!(self, Self::Touchpad | Self::Touchscreen)
    }
}

/// The kinds to borrow, whether the environment chose them, and what could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    pub kinds: Vec<Kind>,
    pub from_env: bool,
    pub errors: Vec<String>,
}

/// The environment's comma list overrides the config's for the run, even when empty.
pub fn wanted(env: Option<&str>, config: &[String]) -> Wanted {
    let (items, from_env, source): (Vec<&str>, bool, &str) = match env {
        Some(list) => (list.split(',').map(str::trim).filter(|s| !s.is_empty()).collect(), true, ENV),
        None => (config.iter().map(|s| s.as_str()).collect(), false, "[debug] nested_devices"),
    };
    let mut out = Wanted { from_env, ..Default::default() };
    for item in items {
        match Kind::parse(item) {
            Some(kind) => out.kinds.push(kind),
            None => out.errors.push(format!(
                "{source}: unknown device set {item:?}; expected touchpad | touchscreen | switches | power_button"
            )),
        }
    }
    out.kinds.sort();
    out.kinds.dedup();
    out
}

/// What udev says about one `/dev/input/event*` node.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Props {
    pub name: String,
    pub keyboard: bool,
    pub mouse: bool,
    pub key: bool,
    pub touchpad: bool,
    pub touchscreen: bool,
    pub switch: bool,
    pub lid_or_tablet: bool,
    pub key_power: bool,
}

/// `None` for a device no wanted kind is about; `Err` names why a matching one is refused.
pub fn select(p: &Props, wanted: &[Kind]) -> Option<Result<Kind, String>> {
    let kind = if p.touchpad {
        Kind::Touchpad
    } else if p.touchscreen {
        Kind::Touchscreen
    } else if p.switch {
        Kind::Switches
    } else if p.name == "Power Button" {
        Kind::PowerButton
    } else {
        return None;
    };
    if !wanted.contains(&kind) {
        return None;
    }
    if p.keyboard || p.mouse {
        return Some(Err("it is a keyboard or a mouse, which are never borrowed".into()));
    }
    Some(match kind {
        Kind::Switches if !p.lid_or_tablet => Err("it has no lid or tablet-mode switch".into()),
        Kind::Switches if p.key => Err("it also sends keys".into()),
        Kind::PowerButton if !p.key_power => Err("it has no KEY_POWER".into()),
        kind => Ok(kind),
    })
}

/// Bit `bit` of a sysfs capability bitmap: hex longs, most significant first.
pub fn bit_set(bitmap: &str, bit: u32) -> bool {
    let words: Vec<&str> = bitmap.split_whitespace().collect();
    let from_end = (bit / 64) as usize;
    let Some(word) = words.len().checked_sub(from_end + 1).and_then(|i| words.get(i)) else { return false };
    u64::from_str_radix(word, 16).is_ok_and(|w| (w >> (bit % 64)) & 1 == 1)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrabAction<K> {
    Grab(K),
    Release(K),
}

/// Whether the grabbable devices should be taken from the host: while focused, until the chord.
#[derive(Debug, Clone)]
pub struct GrabState<K> {
    focused: bool,
    released: bool,
    devices: Vec<(K, bool)>,
}

impl<K> Default for GrabState<K> {
    fn default() -> Self {
        Self { focused: false, released: false, devices: Vec::new() }
    }
}

impl<K: Clone + PartialEq> GrabState<K> {
    pub fn wanted(&self) -> bool {
        self.focused && !self.released
    }

    pub fn focus(&mut self, focused: bool) -> Vec<GrabAction<K>> {
        if focused && !self.focused {
            self.released = false;
        }
        self.focused = focused;
        self.settle()
    }

    /// The release chord: everything goes back until the next focus-in.
    pub fn release(&mut self) -> Vec<GrabAction<K>> {
        self.released = true;
        self.settle()
    }

    pub fn added(&mut self, key: K) -> Vec<GrabAction<K>> {
        if !self.devices.iter().any(|(k, _)| *k == key) {
            self.devices.push((key, false));
        }
        self.settle()
    }

    /// The device is gone and its fd with it, so there is nothing to release.
    pub fn removed(&mut self, key: &K) {
        self.devices.retain(|(k, _)| k != key);
    }

    /// A grab the kernel refused: not held, and not retried until the next change.
    pub fn failed(&mut self, key: &K) {
        if let Some((_, held)) = self.devices.iter_mut().find(|(k, _)| k == key) {
            *held = false;
        }
    }

    pub fn held(&self) -> Vec<K> {
        self.devices.iter().filter(|(_, h)| *h).map(|(k, _)| k.clone()).collect()
    }

    pub fn has_devices(&self) -> bool {
        !self.devices.is_empty()
    }

    fn settle(&mut self) -> Vec<GrabAction<K>> {
        let wanted = self.wanted();
        let mut actions = Vec::new();
        for (key, held) in &mut self.devices {
            if wanted != *held {
                *held = wanted;
                actions.push(if wanted { GrabAction::Grab(key.clone()) } else { GrabAction::Release(key.clone()) });
            }
        }
        actions
    }
}

/// Opens every device read-write and non-blocking, keeping each fd so it can be grabbed.
struct PathInterface {
    fds: Rc<RefCell<HashMap<PathBuf, RawFd>>>,
    errors: Rc<RefCell<HashMap<PathBuf, i32>>>,
}

impl LibinputInterface for PathInterface {
    fn open_restricted(&mut self, path: &Path, _flags: i32) -> Result<OwnedFd, i32> {
        let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| libc::EINVAL)?;
        // SAFETY: a valid NUL-terminated path; the returned fd is owned by the OwnedFd below.
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO);
            self.errors.borrow_mut().insert(path.to_path_buf(), errno);
            return Err(errno);
        }
        self.fds.borrow_mut().insert(path.to_path_buf(), fd);
        // SAFETY: `fd` was just opened and nothing else owns it.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn close_restricted(&mut self, fd: OwnedFd) {
        let raw = fd.as_raw_fd();
        self.fds.borrow_mut().retain(|_, v| *v != raw);
    }
}

struct Opened {
    path: PathBuf,
    kind: Kind,
    name: String,
    device: Device,
}

pub struct Borrowed {
    libinput: Libinput,
    fds: Rc<RefCell<HashMap<PathBuf, RawFd>>>,
    errors: Rc<RefCell<HashMap<PathBuf, i32>>>,
    opened: Vec<Opened>,
    kinds: Vec<Kind>,
    from_env: bool,
    grabs: GrabState<PathBuf>,
    power_key_live: bool,
}

impl Borrowed {
    fn grab(&self, path: &Path, on: bool) -> Result<(), std::io::Error> {
        let fd = *self.fds.borrow().get(path).ok_or_else(|| std::io::Error::from_raw_os_error(libc::EBADF))?;
        // SAFETY: `fd` is a live evdev fd libinput holds open; EVIOCGRAB takes an int by value.
        let rc = unsafe { libc::ioctl(fd, EVIOCGRAB, libc::c_int::from(on)) };
        if rc < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
    }

    fn name_of(&self, path: &Path) -> String {
        self.opened.iter().find(|o| o.path == path).map_or_else(|| path.display().to_string(), |o| o.name.clone())
    }
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        for path in self.grabs.held() {
            let _ = self.grab(&path, false);
        }
    }
}

struct Candidate {
    path: PathBuf,
    props: Props,
}

fn candidates() -> Vec<Candidate> {
    use smithay::reexports::udev;
    let mut enumerator = match udev::Enumerator::new() {
        Ok(e) => e,
        Err(err) => {
            tracing::warn!("cannot list input devices through udev: {err}");
            return Vec::new();
        }
    };
    if enumerator.match_subsystem("input").is_err() {
        return Vec::new();
    }
    let Ok(devices) = enumerator.scan_devices() else { return Vec::new() };
    let mut out: Vec<Candidate> = devices
        .filter(|d| d.sysname().as_bytes().starts_with(b"event"))
        .filter_map(|d| {
            let path = d.devnode()?.to_path_buf();
            let flag = |key: &str| d.property_value(key).is_some_and(|v| v == "1");
            let parent = d.parent();
            let attr = |key: &str| {
                parent.as_ref().and_then(|p| p.attribute_value(key)).map(|v| v.to_string_lossy().into_owned()).unwrap_or_default()
            };
            let sw = attr("capabilities/sw");
            Some(Candidate {
                path,
                props: Props {
                    name: attr("name"),
                    keyboard: flag("ID_INPUT_KEYBOARD"),
                    mouse: flag("ID_INPUT_MOUSE"),
                    key: flag("ID_INPUT_KEY"),
                    touchpad: flag("ID_INPUT_TOUCHPAD"),
                    touchscreen: flag("ID_INPUT_TOUCHSCREEN"),
                    switch: flag("ID_INPUT_SWITCH"),
                    lid_or_tablet: bit_set(&sw, SW_LID) || bit_set(&sw, SW_TABLET_MODE),
                    key_power: bit_set(&attr("capabilities/key"), KEY_POWER),
                },
            })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn open_failure(errno: Option<i32>) -> String {
    match errno {
        Some(libc::EACCES) | Some(libc::EPERM) => "permission denied: the user must be in the `input` group".into(),
        Some(errno) => std::io::Error::from_raw_os_error(errno).to_string(),
        None => "libinput refused it".into(),
    }
}

impl SpatilState {
    /// Nested start-up: the path context, its calloop source, and the devices the config asks for.
    pub fn start_borrowing(&mut self) {
        let env = std::env::var(ENV).ok();
        let wanted = wanted(env.as_deref(), &self.config.debug.nested_devices);
        for error in &wanted.errors {
            tracing::warn!("{error}; ignoring it");
        }
        let fds = Rc::new(RefCell::new(HashMap::new()));
        let errors = Rc::new(RefCell::new(HashMap::new()));
        let libinput = Libinput::new_from_path(PathInterface { fds: fds.clone(), errors: errors.clone() });
        let source = LibinputInputBackend::new(libinput.clone());
        let inserted = self.loop_handle.insert_source(source, |event, _, state: &mut SpatilState| {
            state.borrowed_input(event);
        });
        if let Err(err) = inserted {
            tracing::warn!("cannot borrow input devices: {err}");
            return;
        }
        self.borrowed = Some(Borrowed {
            libinput,
            fds,
            errors,
            opened: Vec::new(),
            kinds: Vec::new(),
            from_env: wanted.from_env,
            grabs: GrabState::default(),
            power_key_live: false,
        });
        if wanted.from_env {
            tracing::info!("{ENV} chooses the borrowed devices for this run");
        }
        self.set_borrowed_kinds(wanted.kinds);
    }

    /// DRM start-up: the setting only means something nested.
    pub fn note_borrowing_ignored(&self) {
        if std::env::var_os(ENV).is_some() || !self.config.debug.nested_devices.is_empty() {
            tracing::info!("[debug] nested_devices and {ENV} are ignored on the real screen");
        }
    }

    /// Hot reload: opens and closes devices to match the new list.
    pub fn reload_borrowed_devices(&mut self, config: &crate::config::SpatilConfig) {
        let Some(borrowed) = self.borrowed.as_ref() else { return };
        if config.debug.nested_devices == self.config.debug.nested_devices {
            return;
        }
        if borrowed.from_env {
            tracing::info!("[debug] nested_devices changed; {ENV} overrides it for this run");
            return;
        }
        let wanted = wanted(None, &config.debug.nested_devices);
        for error in &wanted.errors {
            tracing::warn!("{error}; ignoring it");
        }
        self.set_borrowed_kinds(wanted.kinds);
    }

    fn set_borrowed_kinds(&mut self, kinds: Vec<Kind>) {
        let Some(borrowed) = self.borrowed.as_mut() else { return };
        let gone: Vec<Device> =
            borrowed.opened.iter().filter(|o| !kinds.contains(&o.kind)).map(|o| o.device.clone()).collect();
        for device in gone {
            borrowed.libinput.path_remove_device(device);
        }
        for candidate in candidates() {
            match select(&candidate.props, &kinds) {
                None => {}
                Some(Err(why)) => {
                    tracing::info!("not borrowing {} ({:?}): {why}", candidate.path.display(), candidate.props.name)
                }
                Some(Ok(_)) if borrowed.opened.iter().any(|o| o.path == candidate.path) => {}
                Some(Ok(kind)) => {
                    let Some(path) = candidate.path.to_str() else { continue };
                    match borrowed.libinput.path_add_device(path) {
                        Some(device) => {
                            tracing::info!("borrowed {} {path} ({:?})", kind.name(), candidate.props.name);
                            borrowed.opened.push(Opened { path: candidate.path, kind, name: candidate.props.name, device });
                        }
                        None => {
                            let errno = borrowed.errors.borrow_mut().remove(&candidate.path);
                            tracing::warn!(
                                "could not borrow {} {path} ({:?}): {}",
                                kind.name(),
                                candidate.props.name,
                                open_failure(errno)
                            );
                        }
                    }
                }
            }
        }
        borrowed.kinds = kinds;
        self.drain_borrowed_device_events();
        self.update_power_key_live();
        if self.borrowed.as_ref().is_some_and(|b| b.grabs.has_devices()) {
            tracing::info!("the borrowed touchpad and touchscreen are taken from the host while this window has focus; {RELEASE_CHORD} gives them back");
        }
    }

    /// Path adds and removes queue their device events without waking the context's fd.
    fn drain_borrowed_device_events(&mut self) {
        let Some(mut libinput) = self.borrowed.as_ref().map(|b| b.libinput.clone()) else { return };
        let mut events = Vec::new();
        for event in &mut libinput {
            match event {
                LiEvent::Device(DeviceEvent::Added(e)) => events.push(InputEvent::DeviceAdded { device: e.device() }),
                LiEvent::Device(DeviceEvent::Removed(e)) => events.push(InputEvent::DeviceRemoved { device: e.device() }),
                _ => {}
            }
        }
        for event in events {
            self.borrowed_input(event);
        }
    }

    fn borrowed_input(&mut self, event: InputEvent<LibinputInputBackend>) {
        match event {
            InputEvent::DeviceAdded { device } => self.borrowed_device_added(device),
            InputEvent::DeviceRemoved { device } => self.borrowed_device_removed(device),
            event => {
                // The host's pointer may be off the window; a borrowed touchpad still drives ours.
                if matches!(
                    event,
                    InputEvent::PointerMotion { .. } | InputEvent::PointerButton { .. } | InputEvent::PointerAxis { .. }
                ) {
                    self.cursor.inside = true;
                }
                self.process_input_event(event);
            }
        }
    }

    fn borrowed_device_added(&mut self, device: Device) {
        let path = Path::new("/dev/input").join(device.sysname());
        self.device_added(device.clone());
        if let Some(kept) = self.input_devices.iter_mut().find(|k| k.device == device) {
            kept.borrowed = true;
        }
        let grabbed = self.borrowed.as_ref().and_then(|b| b.opened.iter().find(|o| o.path == path)).is_some_and(|o| o.kind.grabbed());
        if grabbed {
            let actions = self.borrowed.as_mut().map(|b| b.grabs.added(path)).unwrap_or_default();
            self.apply_grabs(actions);
        }
    }

    fn borrowed_device_removed(&mut self, device: Device) {
        let path = Path::new("/dev/input").join(device.sysname());
        self.device_removed(&device);
        if let Some(borrowed) = self.borrowed.as_mut() {
            borrowed.grabs.removed(&path);
            if let Some(index) = borrowed.opened.iter().position(|o| o.path == path) {
                let gone = borrowed.opened.remove(index);
                tracing::info!("gave back {} {} ({:?})", gone.kind.name(), path.display(), gone.name);
            }
        }
        self.update_power_key_live();
    }

    fn apply_grabs(&mut self, actions: Vec<GrabAction<PathBuf>>) {
        let Some(borrowed) = self.borrowed.as_mut() else { return };
        for action in actions {
            let (path, on) = match &action {
                GrabAction::Grab(path) => (path, true),
                GrabAction::Release(path) => (path, false),
            };
            let name = borrowed.name_of(path);
            match borrowed.grab(path, on) {
                Ok(()) if on => tracing::info!("{name:?} grabbed: the host no longer sees it; {RELEASE_CHORD} gives it back"),
                Ok(()) => tracing::info!("{name:?} released to the host"),
                Err(err) => {
                    tracing::warn!("{} {name:?} failed: {err}", if on { "grabbing" } else { "releasing" });
                    borrowed.grabs.failed(path);
                }
            }
        }
    }

    /// The nested window gained or lost the host's keyboard focus.
    pub fn borrow_focus(&mut self, focused: bool) {
        let actions = self.borrowed.as_mut().map(|b| b.grabs.focus(focused)).unwrap_or_default();
        self.apply_grabs(actions);
    }

    /// The release chord, nested and only while something grabbable is borrowed.
    pub fn is_grab_release_chord(&self, mods: &ModifiersState, sym: Keysym) -> bool {
        self.borrowed.as_ref().is_some_and(|b| b.grabs.has_devices())
            && mods.logo
            && mods.alt
            && !mods.ctrl
            && !mods.shift
            && sym.raw() == keysyms::KEY_F6
    }

    pub fn release_borrowed_grabs(&mut self) {
        let actions = self.borrowed.as_mut().map(|b| b.grabs.release()).unwrap_or_default();
        if actions.is_empty() {
            tracing::info!("{RELEASE_CHORD}: nothing is grabbed");
        }
        self.apply_grabs(actions);
    }

    /// A borrowed touchscreen replaces the host's forwarded touches, which would double them.
    pub fn touchscreen_borrowed(&self) -> bool {
        self.borrowed.as_ref().is_some_and(|b| b.opened.iter().any(|o| o.kind == Kind::Touchscreen))
    }

    fn update_power_key_live(&mut self) {
        let Some(borrowed) = self.borrowed.as_mut() else { return };
        let live = borrowed.opened.iter().any(|o| o.kind == Kind::PowerButton);
        if live == borrowed.power_key_live {
            return;
        }
        borrowed.power_key_live = live;
        self.logind_send(LogindRequest::PowerKeyLive(live));
        if !live {
            tracing::info!("the power button is no longer borrowed; logind's power-key inhibitor is dry-run again");
        } else if self.power_key_menu(&self.config) {
            tracing::warn!(
                "nested Spatil holds logind's power-key inhibitor: the power key opens the Session panel \
                 instead of logind's action until Spatil exits"
            );
        } else {
            tracing::warn!(
                "the power button is borrowed but [session] power_key is not \"menu\": pressing it does \
                 logind's HandlePowerKey (often power off)"
            );
        }
    }

    /// Borrowed devices for bug bundles and the log.
    pub fn borrowed_report(&self) -> serde_json::Value {
        let Some(b) = self.borrowed.as_ref() else { return serde_json::Value::Null };
        serde_json::json!({
            "kinds": b.kinds.iter().map(|k| k.name()).collect::<Vec<_>>(),
            "from_env": b.from_env,
            "grabbed": b.grabs.held().iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "devices": b.opened.iter().map(|o| serde_json::json!({
                "path": o.path.display().to_string(),
                "kind": o.kind.name(),
                "name": o.name,
            })).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_config_list_is_read_sorted_and_deduplicated() {
        let w = wanted(None, &s(&["switches", "touchpad", "switches"]));
        assert_eq!(w.kinds, vec![Kind::Touchpad, Kind::Switches]);
        assert!(!w.from_env);
        assert!(w.errors.is_empty());
    }

    #[test]
    fn the_environment_overrides_the_config_even_when_empty() {
        let w = wanted(Some("touchscreen, power_button"), &s(&["touchpad"]));
        assert_eq!(w.kinds, vec![Kind::Touchscreen, Kind::PowerButton]);
        assert!(w.from_env);
        let none = wanted(Some(""), &s(&["touchpad"]));
        assert!(none.kinds.is_empty() && none.from_env, "an empty variable borrows nothing for the run");
    }

    #[test]
    fn unknown_names_are_reported_and_the_rest_kept() {
        let w = wanted(None, &s(&["keyboard", "touchpad"]));
        assert_eq!(w.kinds, vec![Kind::Touchpad]);
        assert_eq!(w.errors.len(), 1);
        assert!(w.errors[0].contains("\"keyboard\"") && w.errors[0].contains("[debug] nested_devices"));
        let e = wanted(Some("mouse"), &[]);
        assert!(e.errors[0].starts_with(ENV));
    }

    const ALL: &[Kind] = &[Kind::Touchpad, Kind::Touchscreen, Kind::Switches, Kind::PowerButton];

    #[test]
    fn this_laptops_devices_are_selected_as_intended() {
        let touchpad = Props { name: "SYNA30BD:00 06CB:CE08".into(), touchpad: true, ..Default::default() };
        let trackpoint = Props { name: "SYNA30BD:00 06CB:CE08".into(), mouse: true, ..Default::default() };
        let screen = Props { name: "ELAN2513:00 04F3:2A5F".into(), touchscreen: true, ..Default::default() };
        let lid = Props { name: "Lid Switch".into(), switch: true, lid_or_tablet: true, ..Default::default() };
        let wmi = Props { name: "HP WMI hotkeys".into(), switch: true, key: true, ..Default::default() };
        let jack = Props { name: "sof-hda-dsp Mic".into(), switch: true, ..Default::default() };
        let power = Props { name: "Power Button".into(), key: true, key_power: true, ..Default::default() };
        let keyboard = Props { name: "AT Translated Set 2 keyboard".into(), key: true, keyboard: true, ..Default::default() };
        let sleep = Props { name: "Sleep Button".into(), key: true, ..Default::default() };

        assert_eq!(select(&touchpad, ALL), Some(Ok(Kind::Touchpad)));
        assert_eq!(select(&trackpoint, ALL), None, "a mouse is never even a candidate");
        assert_eq!(select(&screen, ALL), Some(Ok(Kind::Touchscreen)));
        assert_eq!(select(&lid, ALL), Some(Ok(Kind::Switches)));
        assert!(matches!(select(&wmi, ALL), Some(Err(why)) if why.contains("lid")));
        assert!(matches!(select(&jack, ALL), Some(Err(_))));
        assert_eq!(select(&power, ALL), Some(Ok(Kind::PowerButton)));
        assert_eq!(select(&keyboard, ALL), None);
        assert_eq!(select(&sleep, ALL), None);
    }

    #[test]
    fn only_wanted_kinds_are_taken() {
        let touchpad = Props { touchpad: true, ..Default::default() };
        let lid = Props { name: "Lid Switch".into(), switch: true, lid_or_tablet: true, ..Default::default() };
        assert_eq!(select(&touchpad, &[Kind::Switches]), None);
        assert_eq!(select(&lid, &[Kind::Switches]), Some(Ok(Kind::Switches)));
        assert_eq!(select(&lid, &[]), None);
    }

    #[test]
    fn keyboards_and_mice_are_refused_whatever_else_they_claim() {
        let odd = Props { touchpad: true, mouse: true, ..Default::default() };
        assert!(matches!(select(&odd, ALL), Some(Err(why)) if why.contains("never")));
        let keys = Props { name: "Power Button".into(), keyboard: true, key_power: true, ..Default::default() };
        assert!(matches!(select(&keys, ALL), Some(Err(_))));
    }

    #[test]
    fn a_switch_that_also_sends_keys_is_refused() {
        let p = Props { switch: true, lid_or_tablet: true, key: true, ..Default::default() };
        assert!(matches!(select(&p, ALL), Some(Err(why)) if why.contains("keys")));
    }

    #[test]
    fn a_power_button_needs_key_power() {
        let p = Props { name: "Power Button".into(), key: true, ..Default::default() };
        assert!(matches!(select(&p, ALL), Some(Err(why)) if why.contains("KEY_POWER")));
    }

    #[test]
    fn capability_bitmaps_read_from_the_last_word() {
        assert!(bit_set("8000 10000000000000 0", KEY_POWER), "the power button's key map");
        assert!(!bit_set("8000 10000000000000 0", 115));
        assert!(bit_set("1", SW_LID));
        assert!(!bit_set("20", SW_LID), "SW_DOCK only");
        assert!(!bit_set("20", SW_TABLET_MODE));
        assert!(bit_set("2", SW_TABLET_MODE));
        assert!(!bit_set("", 0));
        assert!(!bit_set("0", 200), "past the end");
        assert!(!bit_set("zz", 0));
    }

    fn grab(k: &str) -> GrabAction<String> {
        GrabAction::Grab(k.into())
    }

    fn release(k: &str) -> GrabAction<String> {
        GrabAction::Release(k.into())
    }

    #[test]
    fn devices_are_grabbed_only_while_focused() {
        let mut g = GrabState::<String>::default();
        assert!(g.added("pad".into()).is_empty(), "not focused yet");
        assert_eq!(g.focus(true), vec![grab("pad")]);
        assert!(g.focus(true).is_empty(), "a repeated focus-in does nothing");
        assert_eq!(g.focus(false), vec![release("pad")]);
        assert!(g.held().is_empty());
    }

    #[test]
    fn the_chord_releases_until_the_next_focus_in() {
        let mut g = GrabState::<String>::default();
        g.added("pad".into());
        g.added("screen".into());
        assert_eq!(g.focus(true), vec![grab("pad"), grab("screen")]);
        assert_eq!(g.release(), vec![release("pad"), release("screen")]);
        assert!(g.release().is_empty());
        assert!(g.focus(true).is_empty(), "still focused: the chord holds");
        assert!(g.added("late".into()).is_empty(), "a device added after the chord stays free");
        assert!(g.focus(false).is_empty());
        assert_eq!(g.focus(true), vec![grab("pad"), grab("screen"), grab("late")]);
    }

    #[test]
    fn a_device_added_while_grabbed_is_grabbed_and_a_removed_one_forgotten() {
        let mut g = GrabState::<String>::default();
        g.focus(true);
        assert_eq!(g.added("pad".into()), vec![grab("pad")]);
        assert!(g.added("pad".into()).is_empty(), "the same device twice is one device");
        g.removed(&"pad".to_string());
        assert!(g.held().is_empty());
        assert!(g.focus(false).is_empty(), "nothing left to release");
        assert!(!g.has_devices());
    }

    #[test]
    fn a_refused_grab_is_not_held() {
        let mut g = GrabState::<String>::default();
        g.added("pad".into());
        g.focus(true);
        g.failed(&"pad".to_string());
        assert!(g.held().is_empty());
        assert!(g.focus(false).is_empty(), "nothing to release after a refused grab");
        assert_eq!(g.focus(true), vec![grab("pad")], "retried on the next focus-in");
    }
}
