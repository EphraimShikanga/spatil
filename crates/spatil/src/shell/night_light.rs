//! Night light: the session's toggle, config and IPC around the shared spring.

pub use spatil_hud::night_light::*;

use crate::redraw::Next;
use crate::state::SpatilState;

impl SpatilState {
    /// The quick toggle and IPC `night_light`.
    pub fn set_night_light(&mut self, on: bool) {
        self.night_light.enabled = on;
        self.shell.card.night_light = on;
    }

    /// A reload applies `enabled` only when it changed, so the quick toggle survives other edits.
    pub fn apply_night_light_config(&mut self, old: &spatil_config::NightLightConfig, new: &spatil_config::NightLightConfig) {
        if old.enabled != new.enabled {
            self.set_night_light(new.enabled);
        }
        self.night_light.temperature = new.temperature;
    }

    pub fn tick_night_light(&mut self, dt_ms: f32) -> Next {
        let changes = self.night_light.tick(dt_ms);
        self.wgpu_state.night_light = self.night_light.current();
        Next::moving(changes)
    }

    pub fn night_light_report(&self) -> serde_json::Value {
        let light = &self.night_light;
        serde_json::json!({
            "enabled": light.enabled,
            "temperature": light.temperature,
            "target": light.target(),
            "current": light.current(),
            "settled": light.settled(),
            "drawn": self.outputs.primary().is_some_and(|o| o.last_frame.night_light),
        })
    }
}

