//! `[[output]]`: each monitor's entry, applied as it joins and again on reload.

use smithay::output::{Mode, Scale};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, Transform};
use spatil_config::{Monitor, OutputEntry, OutputTransform};

use crate::handlers::output_management::{HeadChange, WantedMode};
use crate::output::{ModeCandidate, OutputInfo, parse_mode_spec, select_mode};
use crate::outputs::{NewOutput, Parked};
use crate::state::SpatilState;

pub fn wl_transform(transform: OutputTransform) -> Transform {
    match transform {
        OutputTransform::Normal => Transform::Normal,
        OutputTransform::Rotate90 => Transform::_90,
        OutputTransform::Rotate180 => Transform::_180,
        OutputTransform::Rotate270 => Transform::_270,
        OutputTransform::Flipped => Transform::Flipped,
        OutputTransform::Flipped90 => Transform::Flipped90,
        OutputTransform::Flipped180 => Transform::Flipped180,
        OutputTransform::Flipped270 => Transform::Flipped270,
    }
}

pub fn transform_name(transform: Transform) -> &'static str {
    OutputTransform::ALL
        .into_iter()
        .find(|t| wl_transform(*t) == transform)
        .unwrap_or_default()
        .as_str()
}

pub fn monitor_of(info: &OutputInfo) -> Monitor<'_> {
    Monitor { connector: &info.name, make: &info.make, model: &info.model, serial: info.serial.as_deref().unwrap_or("") }
}

/// The mode `spec` ("auto", "WxH", "WxH@Hz") picks from `modes`, as `[[output]] mode` does.
pub fn mode_from_spec(modes: &[Mode], preferred: Option<Mode>, spec: &str) -> Option<Mode> {
    let request = match spec.trim() {
        "auto" => None,
        other => Some(parse_mode_spec(other)?),
    };
    let candidates: Vec<ModeCandidate> = modes
        .iter()
        .map(|m| ModeCandidate {
            width: m.size.w.clamp(0, u16::MAX as i32) as u16,
            height: m.size.h.clamp(0, u16::MAX as i32) as u16,
            refresh_mhz: m.refresh.max(0) as u32,
            preferred: Some(*m) == preferred,
        })
        .collect();
    let picked = select_mode(&candidates, request).map(|i| modes[i])?;
    // `select_mode` falls back to the preferred mode for a size it doesn't have; a command
    // asking for one gets an error instead.
    match request {
        Some((w, h, _)) if picked.size.w != w as i32 || picked.size.h != h as i32 => None,
        _ => Some(picked),
    }
}

/// What an entry asks of its output; without one, the output runs as it always did.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub mode: String,
    pub position: Option<Point<i32, Logical>>,
    pub scale: f64,
    pub transform: Transform,
    pub enabled: bool,
}

impl Applied {
    pub fn of(entry: Option<&OutputEntry>) -> Self {
        match entry {
            Some(entry) => Self {
                mode: entry.mode.clone(),
                position: entry.position.map(|[x, y]| (x, y).into()),
                scale: entry.clamped_scale(),
                transform: wl_transform(entry.transform_mode().0),
                enabled: entry.enabled,
            },
            None => Self { mode: "auto".into(), position: None, scale: 1.0, transform: Transform::Normal, enabled: true },
        }
    }
}

impl SpatilState {
    pub fn output_entry(&self, info: &OutputInfo) -> Option<&OutputEntry> {
        self.config.output_for(&monitor_of(info))
    }

    pub fn applied(&self, info: &OutputInfo) -> Applied {
        Applied::of(self.output_entry(info))
    }

    /// Reload: every output takes its entry again (transform, scale, position, enabled, mode).
    pub fn apply_output_config(&mut self) {
        for entry in &self.config.output {
            if let Some(error) = entry.transform_mode().1 {
                tracing::warn!("{error}");
            }
            if [&entry.connector, &entry.make, &entry.model, &entry.serial].iter().all(|c| c.trim().is_empty()) {
                tracing::warn!("an [[output]] entry names no match, make, model or serial: it is for no monitor");
            }
        }
        let names: Vec<String> = self.outputs.iter().map(|s| s.name().to_string()).collect();
        for name in names {
            let Some(slot) = self.outputs.by_name(&name) else { continue };
            let want = self.applied(&slot.info);
            self.set_output_transform(&name, want.transform);
            self.set_output_scale(&name, want.scale);
            if let Some(slot) = self.outputs.by_name_mut(&name) {
                slot.wanted_position = want.position;
            }
        }
        self.outputs_rearranged();
        self.apply_enabled();
        self.request_output_modes();
        self.broadcast_outputs();
    }

    /// Outputs their entry turns off leave the layout, kept dark; those turned back on return.
    /// Never the last screen.
    pub(crate) fn apply_enabled(&mut self) {
        let off: Vec<String> = self
            .outputs
            .iter()
            .filter(|s| !self.applied(&s.info).enabled)
            .map(|s| s.name().to_string())
            .collect();
        for name in off {
            if self.outputs.len() <= 1 {
                tracing::warn!("[[output]] enabled = false for {name}, but it is the only screen on: it stays on");
                break;
            }
            self.disable_output(&name);
        }
        let mut index = 0;
        while index < self.outputs.disabled.len() {
            if !self.applied(&self.outputs.disabled[index].info).enabled {
                index += 1;
                continue;
            }
            let name = self.outputs.disabled[index].info.name.clone();
            self.enable_output(&name);
        }
    }

    /// A disabled output comes back into the layout.
    pub(crate) fn enable_output(&mut self, name: &str) {
        let Some(index) = self.outputs.disabled.iter().position(|p| p.info.name == name) else { return };
        let Parked { info, target, target_size } = self.outputs.disabled.remove(index);
        let name = self.add_output(NewOutput { info, target, target_size });
        tracing::info!("output {name} enabled");
        if let Some(index) = self.outputs.index_of(&name) {
            self.rejoin_output(index);
        }
    }

    /// Turns an output's picture; the target keeps its size and the upright size follows.
    pub(crate) fn set_output_transform(&mut self, name: &str, transform: Transform) {
        let Some(slot) = self.outputs.by_name_mut(name) else { return };
        if slot.transform == transform {
            return;
        }
        let target = slot.target_size();
        slot.transform = transform;
        slot.output.change_current_state(None, Some(transform), None, None);
        tracing::info!("output {name} transform {}", transform_name(transform));
        self.resize_output(name, target.0, target.1);
    }

    /// The output's scale: its logical size, `wl_output`'s scale and Familiar's. The caller
    /// rearranges.
    pub(crate) fn set_output_scale(&mut self, name: &str, scale: f64) {
        let scale = scale.clamp(0.5, 4.0);
        let Some(slot) = self.outputs.by_name_mut(name) else { return };
        slot.requested_scale = scale;
        if (slot.scale - scale).abs() < 1e-6 {
            return;
        }
        slot.scale = scale;
        slot.output.change_current_state(None, None, Some(output_scale(scale)), None);
        tracing::info!("output {name} scale {scale}");
    }

    /// After outputs moved, turned or came and went: the layout, Familiar, the pointer, layers,
    /// maximized windows, lock surfaces and raised windows follow.
    pub(crate) fn outputs_rearranged(&mut self) {
        self.outputs.relayout();
        self.sync_hud();
        self.pointer_location = self.outputs.clamp(self.pointer_location);
        self.rearrange_layers();
        self.refit_maximized_windows();
        self.configure_lock_surfaces();
        self.repose_raised();
    }

    /// An output that joins disabled: kept dark, out of the layout, ready to turn on.
    pub(crate) fn hold_disabled(&mut self, new: NewOutput) {
        let NewOutput { info, mut target, target_size } = new;
        let cleared = self.park_target(&mut target);
        let name = info.name.clone();
        self.outputs.disabled.push(Parked { info, target, target_size });
        if !cleared {
            self.retry_disabled_clear(name, 30);
        }
        self.sync_output_heads();
    }

    pub(crate) fn disable_output(&mut self, name: &str) {
        let slot = match self.detach_output(name) {
            Ok(slot) => slot,
            Err(err) => return tracing::warn!("cannot disable {name}: {err}"),
        };
        tracing::info!("output {name} disabled");
        let target_size = slot.target_size();
        self.hold_disabled(NewOutput { info: slot.info, target: slot.target, target_size });
    }

    /// A flip was still in flight when the output was disabled: its CRTC goes off a moment later.
    fn retry_disabled_clear(&mut self, name: String, tries: u32) {
        let timer = Timer::from_duration(std::time::Duration::from_millis(16));
        let inserted = self.loop_handle.insert_source(timer, move |_, _, state: &mut SpatilState| {
            let Some(index) = state.outputs.disabled.iter().position(|p| p.info.name == name) else {
                return TimeoutAction::Drop;
            };
            let mut parked = state.outputs.disabled.remove(index);
            let cleared = state.park_target(&mut parked.target);
            state.outputs.disabled.insert(index, parked);
            if !cleared && tries > 1 {
                state.retry_disabled_clear(name.clone(), tries - 1);
            } else if !cleared {
                tracing::warn!("disabled output {name}'s display could not be turned off");
            }
            TimeoutAction::Drop
        });
        if let Err(err) = inserted {
            tracing::warn!("cannot retry turning a disabled output off: {err}");
        }
    }
}

impl SpatilState {
    /// IPC `output <name> <key> <value>`: one change to one output, checked and applied as a
    /// display tool's configuration is. Like a tool's, it lasts until the config is saved.
    pub fn output_command(&mut self, text: &str, args: &[f32]) -> Result<(), String> {
        let mut words = text.split_whitespace();
        let (Some(name), Some(key)) = (words.next(), words.next()) else {
            return Err("output needs <name> <key> <value>".into());
        };
        let value: Vec<&str> = words.collect();
        if key == "brightness" {
            let percent = args.first().copied().ok_or_else(|| format!("output {name} brightness needs a number"))?;
            if !(0.0..=100.0).contains(&percent) {
                return Err("brightness is 0 to 100".into());
            }
            return self.set_output_brightness(name, percent / 100.0);
        }
        self.sync_output_heads();
        let heads = self.head_states();
        let head = heads.iter().find(|h| h.name == name).ok_or_else(|| format!("no output called {name}"))?;
        let mut config: Vec<(String, Option<HeadChange>)> =
            heads.iter().map(|h| (h.name.clone(), h.enabled.then(HeadChange::default))).collect();
        let index = config.iter().position(|(n, _)| n == name).unwrap_or_default();
        let number = |i: usize| args.get(i).copied().ok_or_else(|| format!("output {name} {key} needs a number"));
        match key {
            "mode" => {
                let spec = value.join(" ");
                let mode = mode_from_spec(&head.modes, head.preferred, &spec)
                    .ok_or_else(|| format!("{name} has no mode {spec:?}"))?;
                enabled_change(&mut config, index)?.mode = Some(WantedMode::Listed(mode));
            }
            "position" => {
                let (x, y) = (number(0)?, number(1)?);
                enabled_change(&mut config, index)?.position = Some((x.round() as i32, y.round() as i32));
            }
            "scale" => {
                let scale = number(0)? as f64;
                if scale <= 0.0 {
                    return Err("a scale is more than 0".into());
                }
                enabled_change(&mut config, index)?.scale = Some(scale);
            }
            "transform" => {
                let spelled = match (value.first(), args.first()) {
                    (Some(word), _) => word.to_string(),
                    (None, Some(n)) => format!("{}", n.round() as i32),
                    (None, None) => String::new(),
                };
                let transform = OutputTransform::parse(&spelled).ok_or_else(|| {
                    format!("transform {spelled:?}: expected normal | 90 | 180 | 270 | flipped | flipped-90 | flipped-180 | flipped-270")
                })?;
                enabled_change(&mut config, index)?.transform = Some(wl_transform(transform));
            }
            "enabled" => {
                let on = match value.first().copied().or_else(|| args.first().map(|n| if *n != 0.0 { "true" } else { "false" })) {
                    Some("true" | "on" | "yes" | "1") => true,
                    Some("false" | "off" | "no" | "0") => false,
                    other => return Err(format!("enabled {other:?}: expected true or false")),
                };
                config[index].1 = on.then(HeadChange::default);
            }
            other => return Err(format!("output: unknown key {other:?}; expected mode, position, scale, transform, enabled or brightness")),
        }
        self.check_head_config(&config)?;
        tracing::info!("output {name} {key}: applied from IPC");
        self.apply_head_config(config);
        Ok(())
    }
}

/// The change for an output that stays on; an error for one that is off.
fn enabled_change(config: &mut [(String, Option<HeadChange>)], index: usize) -> Result<&mut HeadChange, String> {
    let (name, change) = &mut config[index];
    change.as_mut().ok_or_else(|| format!("{name} is disabled; `output {name} enabled true` first"))
}

/// Integer scales stay integer, so `wl_output.scale` and xdg-output agree with older clients.
pub(crate) fn output_scale(scale: f64) -> Scale {
    if (scale - scale.round()).abs() < 1e-6 { Scale::Integer(scale.round() as i32) } else { Scale::Fractional(scale) }
}

#[cfg(test)]
#[path = "tests/output_config.rs"]
mod tests;
