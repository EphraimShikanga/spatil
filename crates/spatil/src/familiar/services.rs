//! What the control centre reads from and asks of the system: live data and actions.

use crate::familiar::card::Slider;
use crate::familiar::control::{ControlData, TrayEntry};
use crate::familiar::ddc::BrightnessTarget;
use crate::familiar::host::{date_line, wifi_network};
use crate::familiar::module::{ModuleId, ModuleState};
use crate::state::SpatilState;

pub use spatil_services::backlight::Backlight;
use spatil_services::bluez::{BtRequest, Group};
use spatil_services::nm::NetRequest;
use spatil_services::pipewire::{Mute, Request as SoundRequest, Target as SoundTarget};

/// False in `--hud-snapshot` runs (and so under `--fixture design`): no service worker starts,
/// so nothing scans, owns a bus name, or reaches logind.
pub fn live_services() -> bool {
    cfg!(not(feature = "design-fixture")) || !std::env::args().any(|a| a == "--hud-snapshot")
}

impl SpatilState {
    pub fn live_control_data(&self, modules: &[ModuleState]) -> ControlData {
        let tray = modules
            .iter()
            .filter(|m| matches!(m.id, ModuleId::Tray(_)) && m.drawable())
            .map(|m| TrayEntry { key: m.id.key(), module: Some(m.id.clone()) })
            .collect();
        let net = &self.net;
        ControlData {
            wifi_available: net.wifi_available,
            wifi_on: net.wifi_on,
            wifi_blocked: net.wifi_blocked,
            wifi_connecting: net.connecting,
            current: net.current.as_ref().map(wifi_network),
            networks: net.networks.iter().map(wifi_network).collect(),
            bluetooth_on: self.bt.as_ref().is_some_and(|b| b.on()),
            bluetooth_blocked: self.bt.as_ref().is_some_and(|b| b.rfkill.hard),
            bluetooth_device: self.bt.as_ref().filter(|b| b.on()).and_then(|b| b.group(Group::Connected).first().map(|d| d.label())),
            battery: self.battery_status.clone(),
            volume: self.audio_status.as_ref().map_or(0.0, |a| a.volume),
            muted: self.audio_status.is_some_and(|a| a.muted),
            mic_muted: self.mic_muted(),
            output: self
                .sound
                .as_ref()
                .and_then(|s| s.master())
                .map(|m| spatil_services::sanitize::sanitize(&m.name))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Output".to_string()),
            brightness: self.backlight.as_ref().map(|b| b.level()),
            display: self.backlight.as_ref().map_or("Display", |b| b.label()).to_string(),
            tray,
            date: date_line(),
        }
    }

    /// The Foot's Settings button: `spatil-settings`, beside this binary or on the PATH, shown
    /// spotlit and transient like the apps the orb launches.
    pub fn launch_settings(&mut self) {
        let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("spatil-settings")));
        let program = beside.filter(|p| p.exists()).map_or("spatil-settings".to_string(), |p| p.display().to_string());
        let mut cmd = std::process::Command::new(&program);
        crate::familiar::launch::apply_child_env(&mut cmd);
        let spawned = crate::familiar::launch::start(cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()));
        match spawned {
            Ok(_) => {
                self.expect_centred_window();
                self.familiar.close_orb();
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
        if self.net.wifi_blocked {
            return;
        }
        self.net.wifi_on = on;
        self.network_request(NetRequest::SetWireless(on));
    }

    pub fn set_bluetooth_powered(&mut self, on: bool) {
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
                self.idle_brightness_changed();
            }
            Slider::Display => {}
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

    /// Applies `change` to the default sink at once, ahead of PipeWire's echo.
    fn with_master(&mut self, change: impl FnOnce(&mut spatil_services::pipewire::Sink)) {
        if let Some(master) = self.sound.as_mut().and_then(|s| s.default_sink.and_then(|i| s.sinks.get_mut(i))) {
            change(master);
            self.sound_local.insert(master.id, (master.volume, std::time::Instant::now()));
            self.refresh_sound();
        }
    }

    /// The brightness keys: one 5% step on the screen under the pointer (the fixture's value
    /// under the fixture); false for a monitor with no brightness control.
    pub fn brightness_step(&mut self, up: bool) -> bool {
        if self.familiar.sampled {
            if let Some(level) = self.familiar.control.brightness.as_mut() {
                let step = spatil_services::backlight::KEY_STEP * if up { 1.0 } else { -1.0 };
                *level = (*level + step).clamp(0.01, 1.0);
            }
            return true;
        }
        match self.brightness_target(self.pointer_output().as_deref()) {
            BrightnessTarget::Panel => {
                if let Some(backlight) = self.backlight.as_mut() {
                    backlight.step(up);
                }
                self.idle_brightness_changed();
                true
            }
            BrightnessTarget::Ddc(name) => self.ddc.as_mut().is_some_and(|d| d.step(&name, up)),
            BrightnessTarget::Nothing => false,
        }
    }

    /// The volume keys: one step on the default sink, capped at 100%. A step up unmutes.
    pub fn volume_step(&mut self, up: bool) {
        let percent = self.config.input.volume_step;
        let delta = percent / 100.0 * if up { 1.0 } else { -1.0 };
        if self.familiar.sampled {
            return self.familiar.turn_volume(delta);
        }
        self.with_master(|m| m.volume = (m.volume + delta).clamp(0.0, 1.0));
        self.sound_request(SoundRequest::StepVolume { target: SoundTarget::DefaultSink, up, percent });
        if up && self.audio_status.is_some_and(|a| a.muted) {
            self.mute_volume(Mute::Off);
        }
    }

    pub fn volume_mute(&mut self) {
        if self.familiar.sampled {
            return self.familiar.set_muted(!self.familiar.control.muted);
        }
        self.mute_volume(Mute::Toggle);
    }

    pub(super) fn mute_volume(&mut self, mute: Mute) {
        self.with_master(|m| m.muted = mute.applied(m.muted));
        self.sound_request(SoundRequest::SetMute { target: SoundTarget::DefaultSink, mute });
    }

    pub(crate) fn mic_muted(&self) -> bool {
        self.sound.as_ref().and_then(|s| s.input()).is_some_and(|source| source.muted)
    }

    pub fn mic_mute(&mut self) {
        if self.familiar.sampled {
            return self.familiar.set_mic_muted(!self.familiar.control.mic_muted);
        }
        self.mute_microphone(Mute::Toggle);
    }

    pub(super) fn mute_microphone(&mut self, mute: Mute) {
        if let Some(source) = self.sound.as_mut().and_then(|s| s.default_source.and_then(|i| s.sources.get_mut(i))) {
            source.muted = mute.applied(source.muted);
            self.refresh_sound();
        }
        self.sound_request(SoundRequest::SetMute { target: SoundTarget::DefaultSource, mute });
    }
}
