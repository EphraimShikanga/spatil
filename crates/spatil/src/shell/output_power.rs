//! Output power: the screen off and on, per output, whoever asks, and waking it with input.

use spatil_ipc::SpatilEvent;

use crate::input::wake::{Gate, WakeInput};
use crate::state::SpatilState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerCause {
    Start,
    Idle,
    Ipc,
    Action,
    Protocol,
    Lid,
    Wake,
    Session,
    Resume,
}

impl PowerCause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Idle => "idle",
            Self::Ipc => "ipc",
            Self::Action => "action",
            Self::Protocol => "protocol",
            Self::Lid => "lid",
            Self::Wake => "input",
            Self::Session => "session",
            Self::Resume => "resume",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputPower {
    pub on: bool,
    pub cause: PowerCause,
}

impl SpatilState {
    /// Every output is off: nothing of the session is on screen.
    pub fn screen_off(&self) -> bool {
        !self.outputs.is_empty() && self.outputs.iter().all(|o| !o.power.on)
    }

    /// The one way the screen goes off or on.
    pub fn set_output_power(&mut self, on: bool, cause: PowerCause) {
        self.wake("a screen's power");
        let mut changed = Vec::new();
        for (index, slot) in self.outputs.iter_mut().enumerate() {
            if slot.power.on != on {
                slot.power = OutputPower { on, cause };
                changed.push(index);
                tracing::info!("output {}: screen {} ({})", slot.name(), if on { "on" } else { "off" }, cause.as_str());
            }
        }
        if changed.is_empty() {
            return;
        }
        for index in changed {
            self.drm_power(index, on);
        }
        self.send_output_power_modes();
        if !on {
            self.confirm_unseen_lock();
        }
        let event = SpatilEvent::with_data("output_power", self.outputs_report());
        self.broadcast_event(&event);
    }

    /// At the top of every input dispatch: true when the input is the screen's to consume.
    pub fn wake_gate(&mut self, input: WakeInput) -> bool {
        let off = self.screen_off();
        match self.wake_gate.gate(input, off) {
            Gate::Deliver => false,
            Gate::Consume => true,
            Gate::Wake => {
                self.note_input();
                self.set_output_power(true, PowerCause::Wake);
                true
            }
        }
    }

    /// A lock still waiting for its first frame when the screen went dark, or to another
    /// desktop, holds now: nothing of ours is on screen, and the next frame is drawn locked.
    pub(crate) fn confirm_unseen_lock(&mut self) {
        if self.screen_off() || self.in_background() {
            self.lock_shown(None);
        }
    }

    pub fn output_power_command(&mut self, text: &str) {
        match text.trim() {
            "on" => self.set_output_power(true, PowerCause::Ipc),
            "off" => self.set_output_power(false, PowerCause::Ipc),
            other => tracing::warn!("output_power needs on or off; got {other:?}"),
        }
    }

    pub fn outputs_report(&self) -> serde_json::Value {
        let orb = self.orb_slot().map(|s| s.name().to_string());
        let outputs: Vec<_> = self
            .outputs
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let rect = o.rect();
                serde_json::json!({
                    "name": o.name(),
                    "power": if o.power.on { "on" } else { "off" },
                    "cause": o.power.cause.as_str(),
                    "primary": i == 0,
                    "orb": orb.as_deref() == Some(o.name()),
                    // What scripts from before the orb had its name look for.
                    "familiar": orb.as_deref() == Some(o.name()),
                    "layers": o.last_frame.hud_layers,
                    "eye": [o.camera.eye.x, o.camera.eye.y, o.camera.eye.z],
                    "target": [o.camera.target.x, o.camera.target.y, o.camera.target.z],
                    "position": [rect.loc.x, rect.loc.y],
                    "size": [rect.size.w, rect.size.h],
                    "render_size": [o.render_size.0, o.render_size.1],
                    "scale": o.scale,
                    "requested_scale": o.requested_scale,
                    "transform": crate::output_config::transform_name(o.transform),
                    "enabled": true,
                    "vrr": self.output_entry(&o.info).is_some_and(|e| e.vrr),
                    "make": o.info.make,
                    "model": o.info.model,
                    "serial": o.info.serial,
                    "mode": mode_report(&o.info.current),
                    "modes": o.info.modes.iter().map(mode_report).collect::<Vec<_>>(),
                    "brightness": self.output_brightness(o.name()),
                    "brightness_control": self.brightness_control(o.name()).as_str(),
                })
            })
            .collect();
        // Disabled outputs last: out of the layout, so no place, camera or power of their own.
        let disabled = self.outputs.disabled.iter().map(|d| {
            let applied = self.applied(&d.info);
            serde_json::json!({
                "name": d.info.name,
                "enabled": false,
                "primary": false,
                "orb": false,
                "familiar": false,
                "transform": crate::output_config::transform_name(applied.transform),
                "requested_scale": applied.scale,
                "vrr": self.output_entry(&d.info).is_some_and(|e| e.vrr),
                "make": d.info.make,
                "model": d.info.model,
                "serial": d.info.serial,
                "mode": mode_report(&d.info.current),
                "modes": d.info.modes.iter().map(mode_report).collect::<Vec<_>>(),
                "brightness": null,
                "brightness_control": "none",
            })
        });
        let mut outputs = outputs;
        outputs.extend(disabled);
        serde_json::json!(outputs)
    }
}

fn mode_report(mode: &smithay::output::Mode) -> serde_json::Value {
    serde_json::json!({ "width": mode.size.w, "height": mode.size.h, "refresh_mhz": mode.refresh })
}
