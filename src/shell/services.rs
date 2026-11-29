//! What the control centre reads from and asks of the system: live data and actions.

use crate::scene::mode::SceneMode;
use crate::shell::card::{Panel, Slider};
use crate::shell::control::{ControlData, TrayEntry};
use crate::shell::demo::Source;
use crate::shell::module::ModuleId;
use crate::shell::nm::NetRequest;
use crate::state::SpatilState;

pub use crate::shell::backlight::Backlight;

/// False in `--hud-snapshot` runs (and so under `--fixture design`): no service worker starts,
/// so nothing scans, owns a bus name, or reaches logind.
pub fn live_services() -> bool {
    !std::env::args().any(|a| a == "--hud-snapshot")
}

impl SpatilState {
    /// Demo under the fixture; otherwise Live when the service is `present`, Absent when not.
    pub fn source(&self, present: bool) -> Source {
        match (self.fixture.is_some(), present) {
            (true, _) => Source::Demo,
            (false, true) => Source::Live,
            (false, false) => Source::Absent,
        }
    }

    /// Where a panel's data comes from; panels without a backend stay Demo.
    pub fn panel_source(&self, panel: Panel) -> Source {
        match panel {
            Panel::Wifi => self.source(self.net.wifi_available),
            _ => Source::Demo,
        }
    }

    pub fn world_label(&self) -> &'static str {
        match self.config.scene_graph.scene_mode() {
            SceneMode::Strata => "Strata",
            SceneMode::Aether => "Aether",
        }
    }

    pub fn live_control_data(&self) -> ControlData {
        let tray = self
            .shell_modules()
            .into_iter()
            .filter(|m| matches!(m.id, ModuleId::Tray(_)) && m.drawable())
            .map(|m| TrayEntry { key: m.id.key(), module: Some(m.id.clone()) })
            .collect();
        let net = &self.net;
        ControlData {
            wifi_available: net.wifi_available,
            wifi_on: net.wifi_on,
            wifi_blocked: net.wifi_blocked,
            wifi_connecting: net.connecting,
            current: net.current.clone(),
            networks: net.networks.clone(),
            bluetooth_on: self.bluetooth_status.as_ref().is_some_and(|b| b.powered),
            bluetooth_device: self.bluetooth_status.as_ref().and_then(|b| b.connected.first().cloned()),
            battery: self.battery_status.clone(),
            volume: self.audio_status.as_ref().map_or(0.0, |a| a.volume),
            output: self.audio_output.clone().unwrap_or_else(|| "Output".to_string()),
            brightness: self.backlight.as_ref().map(|b| b.level()),
            display: self.backlight.as_ref().map_or("Display", |b| b.label()).to_string(),
            tray,
            date: crate::shell::card::date_line(),
        }
    }

    /// The Foot's Settings button: `spatil-settings`, beside this binary or on the PATH, shown
    /// spotlit and transient like the apps the orb launches.
    pub fn launch_settings(&mut self) {
        let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("spatil-settings")));
        let program = beside.filter(|p| p.exists()).map_or("spatil-settings".to_string(), |p| p.display().to_string());
        let spawned = std::process::Command::new(&program)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .spawn();
        match spawned {
            Ok(_) => {
                self.expect_centred_window();
                self.close_orb();
            }
            Err(err) => tracing::warn!("could not start {program}: {err}"),
        }
    }

    pub fn network_request(&mut self, request: NetRequest) {
        match &self.net_requests {
            Some(tx) => {
                let _ = tx.send(request);
            }
            None => tracing::debug!("no NetworkManager connection for {request:?}"),
        }
    }

    pub fn set_wireless_enabled(&mut self, on: bool) {
        if let Some(fixture) = self.fixture.as_mut() {
            fixture.wifi_on = on;
            return;
        }
        if self.net.wifi_blocked {
            return;
        }
        self.net.wifi_on = on;
        self.network_request(NetRequest::SetWireless(on));
    }

    pub fn set_bluetooth_powered(&mut self, on: bool) {
        if let Some(fixture) = self.fixture.as_mut() {
            fixture.bluetooth_on = on;
            return;
        }
        if let Some(status) = self.bluetooth_status.as_mut() {
            status.powered = on;
        }
        crate::shell::bluetooth::set_powered(on);
    }

    pub fn set_slider(&mut self, slider: Slider, value: f32) {
        let value = value.clamp(0.0, 1.0);
        if let Some(fixture) = self.fixture.as_mut() {
            match slider {
                Slider::Volume => fixture.volume = value,
                Slider::Brightness => fixture.brightness = Some(value),
                Slider::App(i) => {
                    if let Some(app) = self.demo.apps.get_mut(i) {
                        app.volume = value;
                    }
                }
            }
            return;
        }
        match slider {
            Slider::Volume => {
                if let Some(audio) = self.audio_status.as_mut() {
                    audio.volume = value;
                }
                crate::shell::audio::set_volume(value);
            }
            Slider::Brightness => {
                if let Some(backlight) = self.backlight.as_mut() {
                    backlight.set(value);
                }
            }
            Slider::App(i) => {
                if let Some(app) = self.demo.apps.get_mut(i) {
                    app.volume = value;
                    crate::shell::demo::log(&format!("{} volume {:.0}%", app.name, value * 100.0));
                }
            }
        }
    }

    /// The brightness keys: one 5% step on the backlight (the fixture's value under the fixture).
    pub fn brightness_step(&mut self, up: bool) {
        if let Some(fixture) = self.fixture.as_mut() {
            if let Some(level) = fixture.brightness.as_mut() {
                let step = crate::shell::backlight::KEY_STEP * if up { 1.0 } else { -1.0 };
                *level = (*level + step).clamp(0.01, 1.0);
            }
            return;
        }
        if let Some(backlight) = self.backlight.as_mut() {
            backlight.step(up);
        }
    }

    /// The volume keys: 5% on the default sink, capped at 100%.
    pub fn volume_step(&mut self, up: bool) {
        let delta = if up { 0.05 } else { -0.05 };
        if let Some(fixture) = self.fixture.as_mut() {
            fixture.volume = (fixture.volume + delta).clamp(0.0, 1.0);
            return;
        }
        if let Some(audio) = self.audio_status.as_mut() {
            audio.volume = (audio.volume + delta).clamp(0.0, 1.0);
        }
        let arg = if up { "5%+" } else { "5%-" };
        crate::shell::audio::wpctl(&["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", arg]);
    }

    pub fn volume_mute(&mut self) {
        if self.fixture.is_some() {
            return;
        }
        if let Some(audio) = self.audio_status.as_mut() {
            audio.muted = !audio.muted;
        }
        crate::shell::audio::wpctl(&["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
    }

    pub fn mic_mute(&mut self) {
        if self.fixture.is_some() {
            return;
        }
        crate::shell::audio::wpctl(&["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]);
    }

    /// The "lock" action (Super+L); stage 7 runs `lock_command` here.
    pub fn lock_session(&mut self) {
        tracing::info!("lock: lock_command not wired");
    }
}
