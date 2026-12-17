//! What the control centre reads from and asks of the system: live data and actions.

use crate::scene::mode::SceneMode;
use crate::services::bluez::{BtRequest, Group};
use crate::familiar::card::{Panel, Slider};
use crate::familiar::control::{ControlData, TrayEntry};
use crate::familiar::sample::Source;
use crate::familiar::module::ModuleId;
use crate::services::nm::NetRequest;
use crate::services::pipewire::{Mute, Request as SoundRequest, Target as SoundTarget};
use crate::state::SpatilState;

pub use crate::services::backlight::Backlight;

/// False in `--hud-snapshot` runs (and so under `--fixture design`): no service worker starts,
/// so nothing scans, owns a bus name, or reaches logind.
pub fn live_services() -> bool {
    cfg!(not(feature = "design-fixture")) || !std::env::args().any(|a| a == "--hud-snapshot")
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
            Panel::Bluetooth => self.source(self.bt.is_some()),
            Panel::Sound => self.source(self.sound.as_ref().is_some_and(|s| !s.sinks.is_empty())),
            Panel::Battery => self.source(self.battery_status.is_some()),
            Panel::Calendar => self.source(self.calendar.model.is_live()),
            Panel::Session => self.source(self.logind.gates.is_some()),
            Panel::Alerts => self.source(self.notify.live()),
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
            bluetooth_on: self.bt.as_ref().is_some_and(|b| b.on()),
            bluetooth_blocked: self.bt.as_ref().is_some_and(|b| b.rfkill.hard),
            bluetooth_device: self.bt.as_ref().filter(|b| b.on()).and_then(|b| b.group(Group::Connected).first().map(|d| d.label())),
            battery: self.battery_status.clone(),
            volume: self.audio_status.as_ref().map_or(0.0, |a| a.volume),
            output: self
                .sound
                .as_ref()
                .and_then(|s| s.master())
                .map(|m| crate::services::sanitize::sanitize(&m.name))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Output".to_string()),
            brightness: self.backlight.as_ref().map(|b| b.level()),
            display: self.backlight.as_ref().map_or("Display", |b| b.label()).to_string(),
            tray,
            date: crate::familiar::card::date_line(),
        }
    }

    /// The Foot's Settings button: `spatil-settings`, beside this binary or on the PATH, shown
    /// spotlit and transient like the apps the orb launches.
    pub fn launch_settings(&mut self) {
        let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("spatil-settings")));
        let program = beside.filter(|p| p.exists()).map_or("spatil-settings".to_string(), |p| p.display().to_string());
        let mut cmd = std::process::Command::new(&program);
        crate::familiar::launch::apply_child_env(&mut cmd);
        let spawned = cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).spawn();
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
        let Some(bt) = self.bt.as_mut() else { return };
        if bt.rfkill.hard {
            return;
        }
        bt.adapter.powered = on;
        if on {
            bt.rfkill.soft = false;
        }
        self.bluetooth_request(BtRequest::SetPowered(on));
    }

    pub fn bluetooth_request(&mut self, request: BtRequest) {
        match &self.bt_requests {
            Some(tx) => {
                let _ = tx.send(request);
            }
            None => tracing::debug!("no BlueZ connection for {request:?}"),
        }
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
                let Some(master) = self.sound.as_mut().and_then(|s| s.default_sink.and_then(|i| s.sinks.get_mut(i))) else {
                    return;
                };
                master.volume = value;
                let target = SoundTarget::Node(master.id);
                self.sound_local.insert(master.id, (value, std::time::Instant::now()));
                self.refresh_sound();
                self.sound_request(SoundRequest::SetVolume { target, volume: value });
            }
            Slider::Brightness => {
                if let Some(backlight) = self.backlight.as_mut() {
                    backlight.set(value);
                }
            }
            Slider::App(i) => {
                let Some(app) = self.sound.as_mut().and_then(|s| s.apps.get_mut(i)) else {
                    return;
                };
                app.volume = value;
                if let Some(&first) = app.ids.first() {
                    self.sound_local.insert(first, (value, std::time::Instant::now()));
                }
                for id in app.ids.clone() {
                    self.sound_request(SoundRequest::SetVolume { target: SoundTarget::Node(id), volume: value });
                }
            }
        }
    }

    /// An app row's volume: the live app's under PipeWire, the demo's otherwise.
    pub fn sound_app_volume(&self, i: usize) -> f32 {
        match self.panel_source(Panel::Sound) {
            Source::Live => self.sound.as_ref().and_then(|s| s.apps.get(i)).map_or(0.0, |a| a.volume),
            _ => self.demo.apps.get(i).map_or(0.0, |a| a.volume),
        }
    }

    /// Applies `change` to the default sink at once, ahead of PipeWire's echo.
    fn with_master(&mut self, change: impl FnOnce(&mut crate::services::pipewire::Sink)) {
        if let Some(master) = self.sound.as_mut().and_then(|s| s.default_sink.and_then(|i| s.sinks.get_mut(i))) {
            change(master);
            self.sound_local.insert(master.id, (master.volume, std::time::Instant::now()));
            self.refresh_sound();
        }
    }

    /// The brightness keys: one 5% step on the backlight (the fixture's value under the fixture).
    pub fn brightness_step(&mut self, up: bool) {
        if let Some(fixture) = self.fixture.as_mut() {
            if let Some(level) = fixture.brightness.as_mut() {
                let step = crate::services::backlight::KEY_STEP * if up { 1.0 } else { -1.0 };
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
        self.with_master(|m| m.volume = (m.volume + delta).clamp(0.0, 1.0));
        self.sound_request(SoundRequest::StepVolume { target: SoundTarget::DefaultSink, up });
    }

    pub fn volume_mute(&mut self) {
        if self.fixture.is_some() {
            return;
        }
        self.with_master(|m| m.muted = !m.muted);
        self.sound_request(SoundRequest::SetMute { target: SoundTarget::DefaultSink, mute: Mute::Toggle });
    }

    pub fn mic_mute(&mut self) {
        if self.fixture.is_some() {
            return;
        }
        if let Some(source) = self.sound.as_mut().and_then(|s| s.default_source.and_then(|i| s.sources.get_mut(i))) {
            source.muted = !source.muted;
            self.refresh_sound();
        }
        self.sound_request(SoundRequest::SetMute { target: SoundTarget::DefaultSource, mute: Mute::Toggle });
    }
}
