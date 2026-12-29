//! The Displays panel's host side: the screens as the panel shows them, and what it asks for.

use spatil_config::OutputModel;
use spatil_config::edit::{Value, set_in_file, set_in_file_array};
use spatil_familiar::system::{DisplayRequest, Displays, Screen};

use crate::familiar::ddc::is_panel;
use crate::state::SpatilState;

/// "1920 × 1080 · 60 Hz", with the decimals only for a rate like 59.94.
pub fn mode_label(mode: &smithay::output::Mode) -> String {
    let hz = mode.refresh as f64 / 1000.0;
    let rate = if (hz - hz.round()).abs() < 0.05 { format!("{}", hz.round() as i64) } else { format!("{hz:.2}") };
    format!("{} × {} · {rate} Hz", mode.size.w, mode.size.h)
}

impl SpatilState {
    pub fn displays_shown(&self) -> Displays {
        let familiar = self.orb_slot().map(|s| s.name().to_string());
        let screens: Vec<Screen> = self
            .outputs
            .iter()
            .map(|o| {
                let r = o.rect();
                let name = o.name().to_string();
                Screen {
                    label: if is_panel(&name) { "Built-in".to_string() } else { self.monitor_label(&name) },
                    rect: [r.loc.x, r.loc.y, r.size.w, r.size.h],
                    mode: mode_label(&o.info.current),
                    brightness: self.output_brightness(&name),
                    scale: o.requested_scale,
                    familiar: familiar.as_deref() == Some(name.as_str()),
                    name,
                }
            })
            .collect();
        Displays {
            selected: screens.iter().position(|s| s.familiar).unwrap_or(0),
            screens,
            model: self.config.outputs.model_mode().0,
        }
    }

    /// Applies at once, then writes the config so the change outlives a reload.
    pub fn display_request(&mut self, request: DisplayRequest) {
        let result = match request {
            DisplayRequest::Move(name, [x, y]) => self
                .output_command(&format!("{name} position"), &[x as f32, y as f32])
                .and_then(|_| self.write_output_key(&name, "position", toml_edit_array(&[x as i64, y as i64]))),
            DisplayRequest::Scale(name, scale) => self
                .output_command(&format!("{name} scale"), &[scale as f32])
                .and_then(|_| self.write_output_key(&name, "scale", scale.into())),
            DisplayRequest::Brightness(name, value) => self.set_output_brightness(&name, value),
            DisplayRequest::Familiar(name) => {
                self.hud_output = Some(name.clone());
                self.sync_hud();
                let mut state = spatil_config::SessionState::load();
                state.shell.familiar_output = Some(name);
                state.save();
                Ok(())
            }
            DisplayRequest::Model(model) => self.set_output_model(model),
        };
        if let Err(err) = result {
            tracing::warn!("displays: {err}");
            self.familiar.card_message(err);
        }
    }

    fn set_output_model(&mut self, model: OutputModel) -> Result<(), String> {
        let old = self.config.outputs.model_mode().0;
        if old == model {
            return Ok(());
        }
        self.config.outputs.model = model.as_str().to_string();
        self.output_model_changed(old);
        self.broadcast_outputs();
        let file = spatil_config::SpatilConfig::config_path().ok_or("no config file to write")?;
        set_in_file(&file, &["outputs", "model"], model.as_str().into())
    }

    /// The `[[output]]` entry this monitor matches, or a new one matching its connector.
    fn write_output_key(&mut self, name: &str, key: &str, value: Value) -> Result<(), String> {
        let info = self.outputs.by_name(name).map(|o| o.info.clone()).ok_or_else(|| format!("no output called {name}"))?;
        let index = self.config.output_index(&crate::output_config::monitor_of(&info));
        let file = spatil_config::SpatilConfig::config_path().ok_or("no config file to write")?;
        set_in_file_array(&file, "output", index, &[("match", name.into())], key, value)
    }
}

fn toml_edit_array(values: &[i64]) -> Value {
    Value::Array(values.iter().copied().collect())
}
