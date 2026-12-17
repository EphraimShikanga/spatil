//! libinput devices: classification and the `[input.touchpad]` / `[input.mouse]` settings.

use smithay::reexports::input::{
    AccelProfile as LiAccel, ClickMethod as LiClick, Device, DeviceCapability, DeviceConfigError,
    ScrollMethod as LiScroll, SendEventsMode, TapButtonMap,
};
use toml::{Table, Value};

use crate::state::SpatilState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceClass {
    Touchpad,
    Mouse,
    Touchscreen,
    Keyboard,
    Switch,
    Other,
}

impl DeviceClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Touchpad => "touchpad",
            Self::Mouse => "mouse",
            Self::Touchscreen => "touchscreen",
            Self::Keyboard => "keyboard",
            Self::Switch => "switch",
            Self::Other => "other",
        }
    }
}

/// What a device reports about itself, enough to classify it.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeviceTraits {
    pub tap_fingers: u32,
    pub pointer: bool,
    pub touch: bool,
    pub keyboard: bool,
    pub switch: bool,
}

pub fn classify(t: DeviceTraits) -> DeviceClass {
    if t.tap_fingers > 0 {
        DeviceClass::Touchpad
    } else if t.pointer {
        DeviceClass::Mouse
    } else if t.touch {
        DeviceClass::Touchscreen
    } else if t.keyboard {
        DeviceClass::Keyboard
    } else if t.switch {
        DeviceClass::Switch
    } else {
        DeviceClass::Other
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapMap {
    Lrm,
    Lmr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollMethod {
    TwoFinger,
    Edge,
    OnButtonDown,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickMethod {
    Clickfinger,
    ButtonAreas,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccelProfile {
    Adaptive,
    Flat,
}

/// One device section; `None` leaves the device's own default.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointerSettings {
    pub tap: Option<bool>,
    pub tap_button_map: Option<TapMap>,
    pub tap_drag: Option<bool>,
    pub tap_drag_lock: Option<bool>,
    pub natural_scroll: Option<bool>,
    pub scroll_method: Option<ScrollMethod>,
    pub click_method: Option<ClickMethod>,
    pub accel_profile: Option<AccelProfile>,
    pub accel_speed: Option<f64>,
    pub disable_while_typing: Option<bool>,
    pub middle_emulation: Option<bool>,
    pub left_handed: Option<bool>,
    pub disable_on_external_mouse: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeviceSettings {
    pub touchpad: PointerSettings,
    pub mouse: PointerSettings,
}

impl DeviceSettings {
    /// The parsed settings and one message per rejected entry.
    pub fn from_config(input: &spatil_config::Input) -> (Self, Vec<String>) {
        let (touchpad, mut errors) = touchpad_settings(&input.touchpad);
        let (mouse, mouse_errors) = mouse_settings(&input.mouse);
        errors.extend(mouse_errors);
        (Self { touchpad, mouse }, errors)
    }
}

const TOUCHPAD_KEYS: &[&str] = &[
    "tap",
    "tap_button_map",
    "tap_drag",
    "tap_drag_lock",
    "natural_scroll",
    "scroll_method",
    "click_method",
    "accel_profile",
    "accel_speed",
    "disable_while_typing",
    "middle_emulation",
    "left_handed",
    "disable_on_external_mouse",
];

const MOUSE_KEYS: &[&str] = &["natural_scroll", "accel_profile", "accel_speed", "middle_emulation", "left_handed"];

pub fn touchpad_settings(table: &Table) -> (PointerSettings, Vec<String>) {
    let (mut settings, errors) = parse_section("input.touchpad", table, TOUCHPAD_KEYS);
    // libinput leaves tap off; ours is on unless the user says otherwise.
    settings.tap.get_or_insert(true);
    (settings, errors)
}

pub fn mouse_settings(table: &Table) -> (PointerSettings, Vec<String>) {
    parse_section("input.mouse", table, MOUSE_KEYS)
}

fn parse_section(section: &str, table: &Table, allowed: &[&str]) -> (PointerSettings, Vec<String>) {
    let mut s = PointerSettings::default();
    let mut errors = Vec::new();
    for (key, value) in table {
        if !allowed.contains(&key.as_str()) {
            errors.push(format!("[{section}] unknown key {key:?}"));
            continue;
        }
        let parsed = match key.as_str() {
            "tap" => boolean(value).map(|v| s.tap = Some(v)),
            "tap_drag" => boolean(value).map(|v| s.tap_drag = Some(v)),
            "tap_drag_lock" => boolean(value).map(|v| s.tap_drag_lock = Some(v)),
            "natural_scroll" => boolean(value).map(|v| s.natural_scroll = Some(v)),
            "disable_while_typing" => boolean(value).map(|v| s.disable_while_typing = Some(v)),
            "middle_emulation" => boolean(value).map(|v| s.middle_emulation = Some(v)),
            "left_handed" => boolean(value).map(|v| s.left_handed = Some(v)),
            "disable_on_external_mouse" => boolean(value).map(|v| s.disable_on_external_mouse = Some(v)),
            "tap_button_map" => {
                word(value, &[("lrm", TapMap::Lrm), ("lmr", TapMap::Lmr)]).map(|v| s.tap_button_map = Some(v))
            }
            "scroll_method" => word(
                value,
                &[
                    ("two_finger", ScrollMethod::TwoFinger),
                    ("edge", ScrollMethod::Edge),
                    ("on_button_down", ScrollMethod::OnButtonDown),
                    ("none", ScrollMethod::None),
                ],
            )
            .map(|v| s.scroll_method = Some(v)),
            "click_method" => word(
                value,
                &[("clickfinger", ClickMethod::Clickfinger), ("button_areas", ClickMethod::ButtonAreas)],
            )
            .map(|v| s.click_method = Some(v)),
            "accel_profile" => word(value, &[("adaptive", AccelProfile::Adaptive), ("flat", AccelProfile::Flat)])
                .map(|v| s.accel_profile = Some(v)),
            "accel_speed" => speed(value).map(|v| s.accel_speed = Some(v)),
            _ => unreachable!("every allowed key is matched"),
        };
        if let Err(why) = parsed {
            errors.push(format!("[{section}] {key} = {value}: {why}"));
        }
    }
    (s, errors)
}

fn boolean(value: &Value) -> Result<bool, String> {
    value.as_bool().ok_or_else(|| "expected true or false".to_string())
}

fn word<T: Copy>(value: &Value, choices: &[(&str, T)]) -> Result<T, String> {
    let names = || choices.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(" | ");
    let text = value.as_str().ok_or_else(|| format!("expected one of {}", names()))?;
    choices
        .iter()
        .find(|(n, _)| *n == text)
        .map(|(_, v)| *v)
        .ok_or_else(|| format!("expected one of {}", names()))
}

fn speed(value: &Value) -> Result<f64, String> {
    let v = match value {
        Value::Float(f) => *f,
        Value::Integer(i) => *i as f64,
        _ => return Err("expected a number from -1.0 to 1.0".to_string()),
    };
    if (-1.0..=1.0).contains(&v) { Ok(v) } else { Err("expected a number from -1.0 to 1.0".to_string()) }
}

pub struct KeptDevice {
    pub device: Device,
    pub class: DeviceClass,
    /// Explicit settings as last applied, for logs and the IPC report.
    pub applied: Vec<(&'static str, serde_json::Value)>,
    /// Keys already reported as unsupported, so each is logged once.
    unsupported: Vec<&'static str>,
    /// Opened by nested Spatil itself rather than the session's seat.
    pub borrowed: bool,
}

fn traits_of(device: &Device) -> DeviceTraits {
    DeviceTraits {
        tap_fingers: device.config_tap_finger_count(),
        pointer: device.has_capability(DeviceCapability::Pointer),
        touch: device.has_capability(DeviceCapability::Touch),
        keyboard: device.has_capability(DeviceCapability::Keyboard),
        switch: device.has_capability(DeviceCapability::Switch),
    }
}

/// One setting: `Some` is applied and recorded, `None` resets to the device default.
struct Applier<'a> {
    device: &'a mut Device,
    applied: Vec<(&'static str, serde_json::Value)>,
    unsupported: &'a mut Vec<&'static str>,
}

impl Applier<'_> {
    fn set<T: Copy + Into<serde_json::Value>>(
        &mut self,
        key: &'static str,
        wanted: Option<T>,
        available: bool,
        apply: impl FnOnce(&mut Device, Option<T>) -> Result<(), DeviceConfigError>,
    ) {
        if !available {
            if wanted.is_some() {
                self.unsupported(key);
            }
            return;
        }
        match (apply(self.device, wanted), wanted) {
            (Ok(()), Some(v)) => self.applied.push((key, v.into())),
            (Err(DeviceConfigError::Unsupported), Some(_)) => self.unsupported(key),
            (Err(DeviceConfigError::Invalid), Some(_)) => {
                tracing::warn!(device = self.device.name(), "libinput rejected {key}");
            }
            (_, None) => {}
        }
    }

    fn unsupported(&mut self, key: &'static str) {
        if !self.unsupported.contains(&key) {
            self.unsupported.push(key);
            tracing::debug!(device = self.device.name(), "{key} is not supported by this device; skipped");
        }
    }
}

fn apply_settings(kept: &mut KeptDevice, s: &PointerSettings) {
    let touchpad = kept.class == DeviceClass::Touchpad;
    let mut a = Applier { device: &mut kept.device, applied: Vec::new(), unsupported: &mut kept.unsupported };

    if touchpad {
        a.set("tap", s.tap, true, |d, v| d.config_tap_set_enabled(v.unwrap_or_else(|| d.config_tap_default_enabled())));
        let map = s.tap_button_map.map(|m| match m {
            TapMap::Lrm => "lrm",
            TapMap::Lmr => "lmr",
        });
        a.set("tap_button_map", map, true, |d, v| {
            let map = match v {
                Some("lmr") => TapButtonMap::LeftMiddleRight,
                Some(_) => TapButtonMap::LeftRightMiddle,
                None => match d.config_tap_default_button_map() {
                    Some(m) => m,
                    None => return Ok(()),
                },
            };
            d.config_tap_set_button_map(map)
        });
        a.set("tap_drag", s.tap_drag, true, |d, v| {
            d.config_tap_set_drag_enabled(v.unwrap_or_else(|| d.config_tap_default_drag_enabled()))
        });
        a.set("tap_drag_lock", s.tap_drag_lock, true, |d, v| {
            d.config_tap_set_drag_lock_enabled(v.unwrap_or_else(|| d.config_tap_default_drag_lock_enabled()))
        });
    }

    let natural = a.device.config_scroll_has_natural_scroll();
    a.set("natural_scroll", s.natural_scroll, natural, |d, v| {
        d.config_scroll_set_natural_scroll_enabled(
            v.unwrap_or_else(|| d.config_scroll_default_natural_scroll_enabled()),
        )
    });

    if touchpad {
        let methods = a.device.config_scroll_methods();
        let scroll = s.scroll_method.map(|m| match m {
            ScrollMethod::TwoFinger => "two_finger",
            ScrollMethod::Edge => "edge",
            ScrollMethod::OnButtonDown => "on_button_down",
            ScrollMethod::None => "none",
        });
        a.set("scroll_method", scroll, !methods.is_empty(), |d, v| {
            let method = match v {
                Some("two_finger") => LiScroll::TwoFinger,
                Some("edge") => LiScroll::Edge,
                Some("on_button_down") => LiScroll::OnButtonDown,
                Some(_) => LiScroll::NoScroll,
                None => match d.config_scroll_default_method() {
                    Some(m) => m,
                    None => return Ok(()),
                },
            };
            if v.is_some() && !methods.contains(&method) {
                return Err(DeviceConfigError::Unsupported);
            }
            d.config_scroll_set_method(method)
        });

        let clicks = a.device.config_click_methods();
        let click = s.click_method.map(|m| match m {
            ClickMethod::Clickfinger => "clickfinger",
            ClickMethod::ButtonAreas => "button_areas",
        });
        a.set("click_method", click, !clicks.is_empty(), |d, v| {
            let method = match v {
                Some("clickfinger") => LiClick::Clickfinger,
                Some(_) => LiClick::ButtonAreas,
                None => match d.config_click_default_method() {
                    Some(m) => m,
                    None => return Ok(()),
                },
            };
            if v.is_some() && !clicks.contains(&method) {
                return Err(DeviceConfigError::Unsupported);
            }
            d.config_click_set_method(method)
        });
    }

    let accel = a.device.config_accel_is_available();
    let profile = s.accel_profile.map(|p| match p {
        AccelProfile::Adaptive => "adaptive",
        AccelProfile::Flat => "flat",
    });
    a.set("accel_profile", profile, accel, |d, v| {
        let profile = match v {
            Some("flat") => LiAccel::Flat,
            Some(_) => LiAccel::Adaptive,
            None => match d.config_accel_default_profile() {
                Some(p) => p,
                None => return Ok(()),
            },
        };
        d.config_accel_set_profile(profile)
    });
    a.set("accel_speed", s.accel_speed, accel, |d, v| {
        d.config_accel_set_speed(v.unwrap_or_else(|| d.config_accel_default_speed()))
    });

    if touchpad {
        let dwt = a.device.config_dwt_is_available();
        a.set("disable_while_typing", s.disable_while_typing, dwt, |d, v| {
            d.config_dwt_set_enabled(v.unwrap_or_else(|| d.config_dwt_default_enabled()))
        });
    }

    let middle = a.device.config_middle_emulation_is_available();
    a.set("middle_emulation", s.middle_emulation, middle, |d, v| {
        d.config_middle_emulation_set_enabled(v.unwrap_or_else(|| d.config_middle_emulation_default_enabled()))
    });
    let left = a.device.config_left_handed_is_available();
    a.set("left_handed", s.left_handed, left, |d, v| {
        d.config_left_handed_set(v.unwrap_or_else(|| d.config_left_handed_default()))
    });

    if touchpad {
        let external = a.device.config_send_events_modes().contains(SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE);
        a.set("disable_on_external_mouse", s.disable_on_external_mouse, external, |d, v| {
            // libinput's default send-events mode is always ENABLED.
            let mode = if v == Some(true) { SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE } else { SendEventsMode::ENABLED };
            d.config_send_events_set_mode(mode)
        });
    }

    kept.applied = a.applied;
    let list: Vec<String> = kept.applied.iter().map(|(k, v)| format!("{k}={v}")).collect();
    tracing::info!(
        "input device {:?} ({}): {}",
        kept.device.name(),
        kept.class.as_str(),
        if list.is_empty() { "device defaults".to_string() } else { list.join(" ") }
    );
}

impl SpatilState {
    pub fn device_added(&mut self, device: Device) {
        let class = classify(traits_of(&device));
        let mut kept = KeptDevice { device, class, applied: Vec::new(), unsupported: Vec::new(), borrowed: false };
        match class {
            DeviceClass::Touchpad => apply_settings(&mut kept, &self.device_settings.touchpad),
            DeviceClass::Mouse => apply_settings(&mut kept, &self.device_settings.mouse),
            _ => tracing::info!("input device {:?} ({})", kept.device.name(), class.as_str()),
        }
        self.input_devices.push(kept);
    }

    pub fn device_removed(&mut self, device: &Device) {
        self.input_devices.retain(|kept| &kept.device != device);
    }

    /// Parses the device sections of `config`, reports bad entries, and re-applies them to
    /// every kept device if they changed.
    pub fn load_device_settings(&mut self, input: &spatil_config::Input, initial: bool) {
        if !initial && input.touchpad == self.config.input.touchpad && input.mouse == self.config.input.mouse {
            return;
        }
        let (settings, errors) = DeviceSettings::from_config(input);
        for error in errors {
            tracing::warn!("{error}; ignoring it");
        }
        if settings == self.device_settings {
            return;
        }
        self.device_settings = settings;
        let settings = self.device_settings.clone();
        for kept in &mut self.input_devices {
            match kept.class {
                DeviceClass::Touchpad => apply_settings(kept, &settings.touchpad),
                DeviceClass::Mouse => apply_settings(kept, &settings.mouse),
                _ => {}
            }
        }
    }

    pub fn input_devices_report(&self) -> serde_json::Value {
        self.input_devices
            .iter()
            .map(|kept| {
                let settings: serde_json::Map<String, serde_json::Value> =
                    kept.applied.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
                let mut entry = serde_json::json!({
                    "name": kept.device.name(),
                    "sysname": kept.device.sysname(),
                    "class": kept.class.as_str(),
                    "settings": settings,
                });
                if kept.borrowed {
                    entry["borrowed"] = true.into();
                }
                entry
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_example_config_matches_the_default_devices() {
        let example: spatil_config::SpatilConfig = toml::from_str(spatil_config::EXAMPLE_CONFIG).unwrap();
        let (devices, errors) = DeviceSettings::from_config(&example.input);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(devices, DeviceSettings::from_config(&Default::default()).0);
    }

    fn table(text: &str) -> Table {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn an_empty_touchpad_section_only_turns_tap_on() {
        let (s, errors) = touchpad_settings(&Table::new());
        assert!(errors.is_empty());
        assert_eq!(s, PointerSettings { tap: Some(true), ..Default::default() });
    }

    #[test]
    fn an_empty_mouse_section_leaves_every_default() {
        let (s, errors) = mouse_settings(&Table::new());
        assert!(errors.is_empty());
        assert_eq!(s, PointerSettings::default());
    }

    #[test]
    fn tap_off_is_honoured() {
        let (s, _) = touchpad_settings(&table("tap = false"));
        assert_eq!(s.tap, Some(false));
    }

    #[test]
    fn every_touchpad_key_maps() {
        let (s, errors) = touchpad_settings(&table(
            r#"
            tap = true
            tap_button_map = "lmr"
            tap_drag = false
            tap_drag_lock = true
            natural_scroll = true
            scroll_method = "edge"
            click_method = "button_areas"
            accel_profile = "flat"
            accel_speed = -0.5
            disable_while_typing = false
            middle_emulation = true
            left_handed = true
            disable_on_external_mouse = true
            "#,
        ));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            s,
            PointerSettings {
                tap: Some(true),
                tap_button_map: Some(TapMap::Lmr),
                tap_drag: Some(false),
                tap_drag_lock: Some(true),
                natural_scroll: Some(true),
                scroll_method: Some(ScrollMethod::Edge),
                click_method: Some(ClickMethod::ButtonAreas),
                accel_profile: Some(AccelProfile::Flat),
                accel_speed: Some(-0.5),
                disable_while_typing: Some(false),
                middle_emulation: Some(true),
                left_handed: Some(true),
                disable_on_external_mouse: Some(true),
            }
        );
    }

    #[test]
    fn scroll_none_and_two_finger_parse() {
        assert_eq!(touchpad_settings(&table(r#"scroll_method = "none""#)).0.scroll_method, Some(ScrollMethod::None));
        assert_eq!(
            touchpad_settings(&table(r#"scroll_method = "two_finger""#)).0.scroll_method,
            Some(ScrollMethod::TwoFinger)
        );
    }

    #[test]
    fn a_bad_entry_is_reported_and_the_rest_still_applies() {
        let (s, errors) = touchpad_settings(&table(
            r#"
            tap_button_map = "rlm"
            natural_scroll = "yes"
            accel_speed = 1.5
            tapp = true
            accel_profile = "flat"
            "#,
        ));
        assert_eq!(errors.len(), 4, "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("tap_button_map") && e.contains("lrm | lmr")));
        assert!(errors.iter().any(|e| e.contains("natural_scroll")));
        assert!(errors.iter().any(|e| e.contains("accel_speed")));
        assert!(errors.iter().any(|e| e.contains("unknown key \"tapp\"")));
        assert_eq!(s.tap_button_map, None);
        assert_eq!(s.natural_scroll, None);
        assert_eq!(s.accel_speed, None);
        assert_eq!(s.accel_profile, Some(AccelProfile::Flat));
        assert_eq!(s.tap, Some(true), "the tap default survives errors elsewhere");
    }

    #[test]
    fn values_are_case_sensitive_words() {
        let (s, errors) = touchpad_settings(&table(r#"click_method = "ClickFinger""#));
        assert_eq!(errors.len(), 1);
        assert_eq!(s.click_method, None);
    }

    #[test]
    fn an_integer_speed_is_a_speed() {
        let (s, errors) = mouse_settings(&table("accel_speed = 1"));
        assert!(errors.is_empty());
        assert_eq!(s.accel_speed, Some(1.0));
    }

    #[test]
    fn touchpad_keys_are_not_mouse_keys() {
        let (s, errors) = mouse_settings(&table("tap = true\nnatural_scroll = true\nscroll_method = \"edge\""));
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors.iter().all(|e| e.starts_with("[input.mouse] unknown key")));
        assert_eq!(s, PointerSettings { natural_scroll: Some(true), ..Default::default() });
    }

    #[test]
    fn config_sections_reach_the_settings() {
        let cfg: spatil_config::SpatilConfig = toml::from_str(
            "[input]\nworld_modifier = \"Alt\"\n[input.touchpad]\nnatural_scroll = false\n[input.mouse]\nleft_handed = true\n",
        )
        .unwrap();
        let (s, errors) = DeviceSettings::from_config(&cfg.input);
        assert!(errors.is_empty());
        assert_eq!(s.touchpad.natural_scroll, Some(false));
        assert_eq!(s.touchpad.tap, Some(true));
        assert_eq!(s.mouse.left_handed, Some(true));
        assert_eq!(cfg.input.world_modifier, "Alt");
    }

    #[test]
    fn classes_go_touchpad_mouse_touchscreen() {
        let t = |tap_fingers, pointer, touch| DeviceTraits { tap_fingers, pointer, touch, ..Default::default() };
        assert_eq!(classify(t(3, true, false)), DeviceClass::Touchpad);
        assert_eq!(classify(t(0, true, false)), DeviceClass::Mouse, "trackpoints and mice");
        assert_eq!(classify(t(0, false, true)), DeviceClass::Touchscreen);
        assert_eq!(classify(DeviceTraits { keyboard: true, ..Default::default() }), DeviceClass::Keyboard);
        assert_eq!(classify(DeviceTraits { switch: true, ..Default::default() }), DeviceClass::Switch);
        assert_eq!(classify(DeviceTraits::default()), DeviceClass::Other);
    }
}
