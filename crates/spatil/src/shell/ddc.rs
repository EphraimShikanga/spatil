//! Which screen's brightness the keys, the Level and IPC act on: the panel's backlight or a monitor's DDC/CI.

use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::ddc::{DdcEvent, DdcMonitors, Probe};

use crate::state::SpatilState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrightnessTarget {
    Panel,
    Ddc(String),
    /// A monitor that doesn't answer DDC, or hasn't yet.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrightnessControl {
    Backlight,
    Ddc,
    Probing,
    None,
}

impl BrightnessControl {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Backlight => "backlight",
            Self::Ddc => "ddc",
            Self::Probing => "probing",
            Self::None => "none",
        }
    }
}

/// The laptop's own panel, driven by its backlight rather than DDC.
pub fn is_panel(name: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|k| name.starts_with(k))
}

/// On DRM; nested only when `[debug] nested_ddc` names host connectors.
pub fn init_ddc(state: &SpatilState) -> Option<DdcMonitors> {
    if state.nested() && state.config.debug.nested_ddc.is_empty() {
        return None;
    }
    let (tx, rx) = channel::<DdcEvent>();
    let inserted = state.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        state.wake("brightness");
        if let Event::Msg(event) = event
            && state.ddc.as_mut().is_some_and(|d| d.apply(event))
        {
            state.broadcast_outputs();
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the DDC event source: {err}");
        return None;
    }
    DdcMonitors::start(tx)
}

impl SpatilState {
    /// Each output DDC drives, with the connector whose bus it uses.
    fn ddc_outputs(&self) -> Vec<(String, String)> {
        let names = self.outputs.iter().map(|o| o.name().to_string());
        if self.nested() {
            names.zip(self.config.debug.nested_ddc.iter().cloned()).collect()
        } else {
            names.filter(|n| !is_panel(n)).map(|n| (n.clone(), n)).collect()
        }
    }

    pub fn sync_ddc(&mut self) {
        let outputs = self.ddc_outputs();
        if let Some(ddc) = self.ddc.as_mut() {
            ddc.sync(&outputs);
        }
    }

    pub fn pointer_output(&self) -> Option<String> {
        let index = self.outputs.index_at(self.pointer_location)?;
        self.outputs.iter().nth(index).map(|o| o.name().to_string())
    }

    /// The panel for any output DDC doesn't drive, so one screen behaves as before.
    pub fn brightness_target(&self, output: Option<&str>) -> BrightnessTarget {
        let (Some(name), Some(ddc)) = (output, self.ddc.as_ref()) else { return BrightnessTarget::Panel };
        match ddc.monitor(name).map(|m| m.probe) {
            None => BrightnessTarget::Panel,
            Some(Probe::Answers { .. }) => BrightnessTarget::Ddc(name.to_string()),
            Some(_) => BrightnessTarget::Nothing,
        }
    }

    pub fn brightness_control(&self, name: &str) -> BrightnessControl {
        match self.ddc.as_ref().and_then(|d| d.monitor(name)).map(|m| m.probe) {
            Some(Probe::Answers { .. }) => BrightnessControl::Ddc,
            Some(Probe::Waiting) => BrightnessControl::Probing,
            Some(Probe::Silent) => BrightnessControl::None,
            None if is_panel(name) && self.backlight.is_some() => BrightnessControl::Backlight,
            None => BrightnessControl::None,
        }
    }

    pub fn output_brightness(&self, name: &str) -> Option<f32> {
        match self.brightness_control(name) {
            BrightnessControl::Ddc => self.ddc.as_ref().and_then(|d| d.level(name)),
            BrightnessControl::Backlight => self.backlight.as_ref().map(|b| b.level()),
            _ => None,
        }
    }

    pub fn set_output_brightness(&mut self, name: &str, value: f32) -> Result<(), String> {
        match self.brightness_control(name) {
            BrightnessControl::Ddc => {
                self.ddc.as_mut().map(|d| d.set(name, value));
            }
            BrightnessControl::Backlight => {
                if let Some(backlight) = self.backlight.as_mut() {
                    backlight.set(value.max(0.01));
                }
                self.idle_brightness_changed();
            }
            BrightnessControl::Probing => return Err(format!("{name} hasn't answered DDC yet")),
            BrightnessControl::None if self.outputs.by_name(name).is_none() => return Err(format!("no output called {name}")),
            BrightnessControl::None => return Err(format!("{name} has no brightness control")),
        }
        tracing::info!("output {name} brightness: applied from IPC");
        Ok(())
    }

    /// The Level's device line for a monitor: its model, else "Display".
    pub fn monitor_label(&self, name: &str) -> String {
        self.outputs
            .by_name(name)
            .map(|o| spatil_services::sanitize::sanitize(o.info.model.trim()))
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "Display".to_string())
    }
}
