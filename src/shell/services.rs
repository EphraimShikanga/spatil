//! What the control centre reads from and asks of the system: live data and actions.

use crate::scene::mode::SceneMode;
use crate::shell::card::{Panel, Slider};
use crate::shell::control::{ControlData, TrayEntry};
use crate::shell::demo::Source;
use crate::shell::module::ModuleId;
use crate::shell::nm::NetRequest;
use crate::state::SpatilState;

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
            // Brightness stays demo for now (PROMPT-ui-complete), shown only with a backlight.
            brightness: self.backlight.as_ref().map(|_| self.demo.brightness),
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
                self.demo.brightness = value;
                crate::shell::demo::log(&format!("brightness {:.0}%", value * 100.0));
            }
            Slider::App(i) => {
                if let Some(app) = self.demo.apps.get_mut(i) {
                    app.volume = value;
                    crate::shell::demo::log(&format!("{} volume {:.0}%", app.name, value * 100.0));
                }
            }
        }
    }
}

/// The first backlight in `/sys/class/backlight`, set through logind so no root is needed.
#[derive(Debug, Clone)]
pub struct Backlight {
    pub name: String,
    pub max: u32,
    pub current: u32,
}

impl Backlight {
    pub fn probe() -> Option<Self> {
        let dir = std::fs::read_dir("/sys/class/backlight").ok()?;
        let mut names: Vec<_> = dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        let name = names.into_iter().next()?;
        let read = |file: &str| -> Option<u32> {
            std::fs::read_to_string(format!("/sys/class/backlight/{name}/{file}")).ok()?.trim().parse().ok()
        };
        let max = read("max_brightness").filter(|m| *m > 0)?;
        let current = read("brightness").unwrap_or(max);
        Some(Self { name, max, current })
    }

    pub fn level(&self) -> f32 {
        self.current as f32 / self.max as f32
    }

    pub fn set(&mut self, value: f32) {
        self.current = (value.clamp(0.0, 1.0) * self.max as f32).round() as u32;
        let (name, current) = (self.name.clone(), self.current);
        let spawned = std::thread::Builder::new().name("spatil-backlight".into()).spawn(move || {
            pollster::block_on(async move {
                let Ok(connection) = zbus::Connection::system().await else { return };
                let reply = connection
                    .call_method(
                        Some("org.freedesktop.login1"),
                        "/org/freedesktop/login1/session/auto",
                        Some("org.freedesktop.login1.Session"),
                        "SetBrightness",
                        &("backlight", name.as_str(), current),
                    )
                    .await;
                if let Err(err) = reply {
                    tracing::warn!("logind SetBrightness failed: {err}");
                }
            });
        });
        if let Err(err) = spawned {
            tracing::warn!("could not start the backlight thread: {err}");
        }
    }
}
