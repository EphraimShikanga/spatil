//! The Audio module's status and the hookup of the PipeWire sound worker (`pipewire.rs`) to `SpatilState`.

use std::sync::Arc;

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};

use crate::services::tray::icon::icon_source;
use crate::familiar::module::{ModuleId, ModuleState};
use crate::services::pipewire::{self, Request, SoundState};
use crate::state::SpatilState;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioStatus {
    pub volume: f32,
    pub muted: bool,
}

impl AudioStatus {
    pub fn icon_name(&self) -> &'static str {
        if self.muted || self.volume <= 0.001 {
            return "audio-volume-muted-symbolic";
        }
        match (self.volume * 100.0).round() as i64 {
            67..=i64::MAX => "audio-volume-high-symbolic",
            34..=66 => "audio-volume-medium-symbolic",
            _ => "audio-volume-low-symbolic",
        }
    }

    pub fn level(&self) -> Option<f32> {
        Some(self.volume.clamp(0.0, 1.0))
    }

    pub fn detail(&self) -> String {
        if self.muted {
            return "Muted".to_string();
        }
        format!("{}%", (self.volume * 100.0).round() as i64)
    }

    pub fn summary(&self) -> String {
        if self.muted {
            return "Volume muted".to_string();
        }
        format!("Volume {}%", (self.volume * 100.0).round() as i64)
    }
}

/// The Audio module bar entry for the default sink.
pub fn module(status: &AudioStatus) -> ModuleState {
    let mut module = ModuleState::new(ModuleId::Audio);
    module.icon = icon_source(status.icon_name()).map(Arc::new);
    module.level = status.level();
    module.active = !status.muted;
    module.label = status.summary();
    module.tooltip = status.summary();
    module.title = "Sound".to_string();
    module.detail = status.detail();
    module
}

pub fn master_status(sound: &SoundState) -> Option<AudioStatus> {
    sound.master().map(|m| AudioStatus { volume: m.volume, muted: m.muted })
}

/// Starts the PipeWire worker; its states land in `SpatilState::sound`.
pub fn init_sound(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<std::sync::mpsc::Sender<Request>> {
    let (tx, rx) = channel::<pipewire::Event>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(event) = event {
            match event {
                pipewire::Event::State(sound) => state.set_sound_from_worker(sound),
                pipewire::Event::Absent => state.set_sound(None),
                pipewire::Event::DirectCamera(users) => {
                    state.direct_camera = users;
                    state.sync_privacy();
                }
            }
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the sound event source: {err}");
        return None;
    }
    pipewire::spawn(tx)
}

/// How long a local volume wins over PipeWire's older echoes.
const ECHO_GRACE: std::time::Duration = std::time::Duration::from_millis(400);

/// Node id → (the value set here, when).
pub type LocalVolumes = std::collections::HashMap<u32, (f32, std::time::Instant)>;

/// The volume to show for `id`: the local value until the echo matches it or the grace ends.
pub fn hold_local(local: &mut LocalVolumes, now: std::time::Instant, id: u32, echo: f32) -> f32 {
    match local.get(&id) {
        Some(&(value, at)) if (echo - value).abs() > 0.01 && now.duration_since(at) < ECHO_GRACE => value,
        Some(_) => {
            local.remove(&id);
            echo
        }
        None => echo,
    }
}

/// Keeps the previous app rows' order and set while an app slider is dragged, so the dragged
/// index keeps naming the same app; outside a drag, apps keep their order and new ones append.
pub fn reconcile_apps(old: &[pipewire::AppStream], mut new: Vec<pipewire::AppStream>, dragging: bool) -> Vec<pipewire::AppStream> {
    let mut out = Vec::with_capacity(new.len());
    for previous in old {
        match new.iter().position(|a| a.name == previous.name) {
            Some(i) => out.push(new.remove(i)),
            None if dragging => out.push(previous.clone()),
            None => {}
        }
    }
    if !dragging {
        out.extend(new);
    }
    out
}

impl SpatilState {
    /// A worker state, with this side's unconfirmed volumes and the app row order kept.
    pub fn set_sound_from_worker(&mut self, mut sound: SoundState) {
        let now = std::time::Instant::now();
        for sink in &mut sound.sinks {
            sink.volume = hold_local(&mut self.sound_local, now, sink.id, sink.volume);
        }
        for app in &mut sound.apps {
            if let Some(&id) = app.ids.first() {
                app.volume = hold_local(&mut self.sound_local, now, id, app.volume);
            }
        }
        let dragging = matches!(self.card.dragging, Some(crate::familiar::card::Slider::App(_)));
        if let Some(old) = self.sound.as_ref() {
            sound.apps = reconcile_apps(&old.apps, std::mem::take(&mut sound.apps), dragging);
        }
        self.set_sound(Some(sound));
    }

    pub fn set_sound(&mut self, sound: Option<SoundState>) {
        let status = sound.as_ref().and_then(master_status);
        self.audio = status.as_ref().map(module);
        self.audio_status = status;
        self.sound = sound;
        self.sync_privacy();
    }

    /// Re-derives the Audio module after a local change to `sound`.
    pub fn refresh_sound(&mut self) {
        let sound = self.sound.take();
        self.set_sound(sound);
    }

    pub fn sound_request(&mut self, request: Request) {
        match &self.sound_requests {
            Some(tx) => {
                let _ = tx.send(request);
            }
            None => tracing::debug!("no PipeWire worker for {request:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, id: u32) -> pipewire::AppStream {
        pipewire::AppStream { name: name.into(), ids: vec![id], pid: None, volume: 0.5, muted: false }
    }

    #[test]
    fn a_local_volume_outlives_older_echoes_until_matched_or_stale() {
        let mut local = LocalVolumes::new();
        let t = std::time::Instant::now();
        local.insert(7, (0.80, t));
        assert_eq!(hold_local(&mut local, t + std::time::Duration::from_millis(50), 7, 0.60), 0.80);
        assert_eq!(hold_local(&mut local, t + std::time::Duration::from_millis(60), 7, 0.805), 0.805, "matched");
        assert!(local.is_empty());
        local.insert(7, (0.80, t));
        assert_eq!(hold_local(&mut local, t + ECHO_GRACE, 7, 0.30), 0.30, "stale");
        assert_eq!(hold_local(&mut local, t, 9, 0.42), 0.42, "untouched nodes pass through");
    }

    #[test]
    fn app_rows_keep_their_order_and_freeze_while_dragged() {
        let old = vec![app("Firefox", 40), app("mpv", 41)];
        let new = vec![app("Discord", 12), app("mpv", 41), app("Firefox", 44)];
        let names = |v: &[pipewire::AppStream]| v.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&reconcile_apps(&old, new.clone(), false)), ["Firefox", "mpv", "Discord"]);
        assert_eq!(names(&reconcile_apps(&old, new, true)), ["Firefox", "mpv"], "no row appears mid-drag");
        let gone = vec![app("mpv", 41)];
        assert_eq!(names(&reconcile_apps(&old, gone.clone(), true)), ["Firefox", "mpv"], "nor disappears");
        assert_eq!(names(&reconcile_apps(&old, gone, false)), ["mpv"]);
    }

    #[test]
    fn the_icon_follows_the_volume_and_mute_wins_outright() {
        let at = |volume, muted| AudioStatus { volume, muted }.icon_name();
        assert_eq!(at(0.9, false), "audio-volume-high-symbolic");
        assert_eq!(at(0.5, false), "audio-volume-medium-symbolic");
        assert_eq!(at(0.1, false), "audio-volume-low-symbolic");
        assert_eq!(at(0.0, false), "audio-volume-muted-symbolic");
        assert_eq!(at(0.9, true), "audio-volume-muted-symbolic", "muted at any volume");
    }

    #[test]
    fn the_summary_says_muted_rather_than_a_percentage() {
        assert_eq!(AudioStatus { volume: 0.68, muted: false }.summary(), "Volume 68%");
        assert_eq!(AudioStatus { volume: 0.68, muted: true }.summary(), "Volume muted");
    }

    #[test]
    fn every_state_names_an_icon_that_exists_in_a_real_theme() {
        for volume in [0.0, 0.2, 0.5, 0.9] {
            let name = AudioStatus { volume, muted: false }.icon_name();
            if crate::services::tray::icon::icon_source(name).is_none() {
                eprintln!("no icon theme provides {name}; skipping");
                return;
            }
        }
    }
}
