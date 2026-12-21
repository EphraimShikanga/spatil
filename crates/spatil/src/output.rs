//! The advertised `wl_output`, described from the DRM connector or the nested window.

use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{Logical, Point};

use crate::state::SpatilState;

#[derive(Debug, Clone)]
pub struct OutputInfo {
    pub name: String,
    pub make: String,
    pub model: String,
    pub serial: Option<String>,
    pub size_mm: (i32, i32),
    pub subpixel: Subpixel,
    pub modes: Vec<Mode>,
    pub current: Mode,
    pub preferred: Option<Mode>,
}

impl OutputInfo {
    pub fn nested(width: i32, height: i32, refresh_mhz: i32) -> Self {
        let mode = Mode { size: (width.max(1), height.max(1)).into(), refresh: refresh_mhz };
        Self {
            name: "nested".into(),
            make: "Spatil".into(),
            model: "Nested".into(),
            serial: None,
            size_mm: (0, 0),
            subpixel: Subpixel::Unknown,
            modes: vec![mode],
            current: mode,
            preferred: Some(mode),
        }
    }

    /// The smithay `Output` and its `wl_output` global, at `position` in the layout.
    pub fn to_output(&self, display_handle: &DisplayHandle, position: Point<i32, Logical>) -> (Output, GlobalId) {
        let output = Output::new(
            self.name.clone(),
            PhysicalProperties {
                size: self.size_mm.into(),
                subpixel: self.subpixel,
                make: self.make.clone(),
                model: self.model.clone(),
            },
        );
        for mode in &self.modes {
            output.add_mode(*mode);
        }
        if let Some(preferred) = self.preferred {
            output.set_preferred(preferred);
        }
        output.change_current_state(Some(self.current), None, Some(Scale::Integer(1)), Some(position));
        let global = output.create_global::<SpatilState>(display_handle);
        (output, global)
    }

    pub fn report(&self) -> serde_json::Value {
        let mode = |m: &Mode| {
            serde_json::json!({
                "width": m.size.w,
                "height": m.size.h,
                "refresh_mhz": m.refresh,
                "current": *m == self.current,
                "preferred": Some(*m) == self.preferred,
            })
        };
        serde_json::json!({
            "name": self.name,
            "make": self.make,
            "model": self.model,
            "serial": self.serial,
            "size_mm": [self.size_mm.0, self.size_mm.1],
            "current": mode(&self.current),
            "modes": self.modes.iter().map(mode).collect::<Vec<_>>(),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EdidIdentity {
    pub make: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
}

impl EdidIdentity {
    pub fn parse(edid: &[u8]) -> Option<Self> {
        let info = libdisplay_info::info::Info::parse_edid(edid).ok()?;
        Some(Self { make: info.make(), model: info.model(), serial: info.serial() })
    }
}

/// `"WxH"` or `"WxH@Hz"`; anything else (including `"auto"`) is `None`.
pub fn parse_mode_spec(spec: &str) -> Option<(u16, u16, Option<u32>)> {
    let (dims, hz) = match spec.split_once('@') {
        Some((d, h)) => (d, Some(h.trim().parse::<f64>().ok()?)),
        None => (spec, None),
    };
    let (w, h) = dims.trim().split_once('x')?;
    let hz = hz.map(|hz| (hz * 1000.0).round() as u32);
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?, hz))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeCandidate {
    pub width: u16,
    pub height: u16,
    pub refresh_mhz: u32,
    pub preferred: bool,
}

/// Which of the connector's modes a request picks. The requested
/// refresh is in mHz and matches to the nearest whole Hz, as people write it.
pub fn select_mode(modes: &[ModeCandidate], request: Option<(u16, u16, Option<u32>)>) -> Option<usize> {
    if modes.is_empty() {
        return None;
    }
    let fallback = || modes.iter().position(|m| m.preferred).unwrap_or(0);
    let Some((w, h, hz)) = request else {
        return Some(fallback());
    };
    let sized = || modes.iter().enumerate().filter(move |(_, m)| m.width == w && m.height == h);
    if let Some(hz) = hz {
        let whole = |mhz: u32| (mhz + 500) / 1000;
        if let Some((i, _)) = sized()
            .filter(|(_, m)| whole(m.refresh_mhz) == whole(hz))
            .min_by_key(|(_, m)| m.refresh_mhz.abs_diff(hz))
        {
            return Some(i);
        }
    }
    sized()
        .max_by_key(|(_, m)| (m.preferred, m.refresh_mhz))
        .map(|(i, _)| i)
        .or_else(|| {
            tracing::warn!("[[output]] mode {w}x{h} is not offered by this connector; using the preferred mode");
            Some(fallback())
        })
}

impl SpatilState {
    /// The one path a mode change takes on both backends. A mode the output never listed
    /// (a nested window resize) replaces the list rather than growing it.
    pub fn set_output_mode(&mut self, name: &str, mode: Mode) {
        let Some(slot) = self.outputs.by_name_mut(name) else { return };
        if slot.info.current == mode {
            return;
        }
        if !slot.info.modes.contains(&mode) {
            for old in slot.info.modes.drain(..) {
                slot.output.delete_mode(old);
            }
            slot.info.modes.push(mode);
            slot.info.preferred = Some(mode);
            slot.output.set_preferred(mode);
        }
        slot.info.current = mode;
        slot.output.change_current_state(Some(mode), None, None, None);
        slot.frame_stats.set_refresh_hz((mode.refresh as u32 + 500) / 1000);
        self.rearrange_layers();
        self.refit_maximized_windows();
        self.configure_lock_surfaces();
        self.sync_output_heads();
        tracing::info!(
            "output {name} mode {}x{}@{:.3}Hz",
            mode.size.w,
            mode.size.h,
            mode.refresh as f64 / 1000.0
        );
    }
}

#[cfg(test)]
#[path = "tests/output.rs"]
mod tests;
