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

#[derive(Debug, Clone, PartialEq)]
pub struct OutputPower {
    pub name: String,
    pub on: bool,
    pub cause: PowerCause,
}

impl SpatilState {
    fn power_outputs(&mut self) -> &mut Vec<OutputPower> {
        if self.output_power.is_empty() {
            self.output_power.push(OutputPower { name: self.output.name(), on: true, cause: PowerCause::Start });
        }
        &mut self.output_power
    }

    /// Every output is off: nothing of the session is on screen.
    pub fn screen_off(&self) -> bool {
        !self.output_power.is_empty() && self.output_power.iter().all(|o| !o.on)
    }

    /// The one way the screen goes off or on.
    pub fn set_output_power(&mut self, on: bool, cause: PowerCause) {
        let mut changed = false;
        for output in self.power_outputs() {
            if output.on != on {
                output.on = on;
                output.cause = cause;
                changed = true;
                tracing::info!("output {}: screen {} ({})", output.name, if on { "on" } else { "off" }, cause.as_str());
            }
        }
        if !changed {
            return;
        }
        self.wgpu_state.output_off = self.screen_off();
        self.drm_power(on);
        self.send_output_power_modes();
        if !on {
            self.confirm_lock_while_dark();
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

    /// A lock still waiting for its first frame when the screen went dark holds now: nothing
    /// is on screen, and the next frame is drawn locked.
    fn confirm_lock_while_dark(&mut self) {
        if self.screen_off() {
            self.lock_shown();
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
        let outputs: Vec<_> = if self.output_power.is_empty() {
            vec![serde_json::json!({ "name": self.output.name(), "power": "on", "cause": PowerCause::Start.as_str() })]
        } else {
            self.output_power
                .iter()
                .map(|o| serde_json::json!({ "name": o.name, "power": if o.on { "on" } else { "off" }, "cause": o.cause.as_str() }))
                .collect()
        };
        serde_json::json!(outputs)
    }
}
