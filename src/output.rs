//! The advertised `wl_output`, described from the DRM connector or the nested window.

use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_server::DisplayHandle;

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

    pub fn to_output(&self, display_handle: &DisplayHandle) -> Output {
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
        output.change_current_state(Some(self.current), None, Some(Scale::Integer(1)), Some((0, 0).into()));
        output.create_global::<SpatilState>(display_handle);
        output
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
            tracing::warn!("[output] mode {w}x{h} is not offered by this connector; using the preferred mode");
            Some(fallback())
        })
}

impl SpatilState {
    /// The one path a mode change takes on both backends. A mode the output never listed
    /// (a nested window resize) replaces the list rather than growing it.
    pub fn set_output_mode(&mut self, mode: Mode) {
        if self.output_info.current == mode {
            return;
        }
        if !self.output_info.modes.contains(&mode) {
            for old in self.output_info.modes.drain(..) {
                self.output.delete_mode(old);
            }
            self.output_info.modes.push(mode);
            self.output_info.preferred = Some(mode);
            self.output.set_preferred(mode);
        }
        self.output_info.current = mode;
        self.output.change_current_state(Some(mode), None, None, None);
        self.frame_stats.set_refresh_hz((mode.refresh as u32 + 500) / 1000);
        self.rearrange_layers();
        self.refit_maximized_windows();
        self.configure_lock_surfaces();
        tracing::info!(
            "output {} mode {}x{}@{:.3}Hz",
            self.output_info.name,
            mode.size.w,
            mode.size.h,
            mode.refresh as f64 / 1000.0
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pnp(id: &str) -> [u8; 2] {
        let c: Vec<u16> = id.bytes().map(|b| (b - b'A' + 1) as u16).collect();
        ((c[0] << 10) | (c[1] << 5) | c[2]).to_be_bytes()
    }

    fn text_descriptor(tag: u8, text: &str) -> [u8; 18] {
        let mut d = [0u8; 18];
        d[3] = tag;
        let mut body = [0x20u8; 13];
        let bytes = text.as_bytes();
        body[..bytes.len()].copy_from_slice(bytes);
        if bytes.len() < 13 {
            body[bytes.len()] = 0x0A;
        }
        d[5..].copy_from_slice(&body);
        d
    }

    /// A 1.4 base block: a 1920x1080@60 detailed timing, a name and a serial descriptor.
    fn edid(make: &str, name: &str, serial: &str) -> Vec<u8> {
        let mut e = vec![0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
        e.extend_from_slice(&pnp(make));
        e.extend_from_slice(&0x1234u16.to_le_bytes());
        e.extend_from_slice(&0u32.to_le_bytes());
        e.extend_from_slice(&[1, 34, 1, 4]);
        e.extend_from_slice(&[0xA5, 34, 19, 120, 0x02]);
        e.extend_from_slice(&[0xEE, 0x91, 0xA3, 0x54, 0x4C, 0x99, 0x26, 0x0F, 0x50, 0x54]);
        e.extend_from_slice(&[0, 0, 0]);
        e.extend_from_slice(&[0x01; 16]);
        e.extend_from_slice(&[
            0x02, 0x3A, 0x80, 0x18, 0x71, 0x38, 0x2D, 0x40, 0x58, 0x2C, 0x45, 0x00, 0x54, 0xBE, 0x10,
            0x00, 0x00, 0x1E,
        ]);
        e.extend_from_slice(&text_descriptor(0xFC, name));
        e.extend_from_slice(&text_descriptor(0xFF, serial));
        e.extend_from_slice(&[0, 0, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        e.push(0);
        let sum = e.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        e.push(0u8.wrapping_sub(sum));
        assert_eq!(e.len(), 128);
        e
    }

    #[test]
    fn edid_gives_model_and_serial_from_their_descriptors() {
        let id = EdidIdentity::parse(&edid("ZZQ", "Test Panel", "SN123")).expect("parses");
        assert_eq!(id.model.as_deref(), Some("Test Panel"));
        assert_eq!(id.serial.as_deref(), Some("SN123"));
        assert_eq!(id.make.as_deref(), Some("PNP(ZZQ)"), "an unregistered PNP id is named as one");
    }

    #[test]
    fn edid_make_resolves_a_registered_pnp_id() {
        let id = EdidIdentity::parse(&edid("BOE", "x", "y")).expect("parses");
        let make = id.make.expect("a make");
        assert!(make.contains("BOE"), "{make}");
    }

    #[test]
    fn a_truncated_edid_is_not_parsed() {
        assert_eq!(EdidIdentity::parse(&edid("ZZQ", "a", "b")[..64]), None);
        assert_eq!(EdidIdentity::parse(&[]), None);
    }

    #[test]
    fn mode_specs_parse_with_and_without_refresh() {
        assert_eq!(parse_mode_spec("1920x1080"), Some((1920, 1080, None)));
        assert_eq!(parse_mode_spec(" 2560 x 1600 @ 165 "), Some((2560, 1600, Some(165_000))));
        assert_eq!(parse_mode_spec("1920x1080@59.94"), Some((1920, 1080, Some(59_940))));
        assert_eq!(parse_mode_spec("auto"), None);
        assert_eq!(parse_mode_spec("1920x1080@fast"), None);
    }

    fn m(width: u16, height: u16, refresh_mhz: u32, preferred: bool) -> ModeCandidate {
        ModeCandidate { width, height, refresh_mhz, preferred }
    }

    #[test]
    fn auto_picks_the_preferred_mode_else_the_first() {
        let modes = [m(1280, 720, 60_000, false), m(1920, 1080, 60_008, true)];
        assert_eq!(select_mode(&modes, None), Some(1));
        let none_preferred = [m(1280, 720, 60_000, false), m(1920, 1080, 60_000, false)];
        assert_eq!(select_mode(&none_preferred, None), Some(0));
        assert_eq!(select_mode(&[], None), None);
    }

    #[test]
    fn a_size_picks_preferred_then_the_fastest() {
        let modes = [
            m(1920, 1080, 60_000, false),
            m(1920, 1080, 144_000, false),
            m(2560, 1440, 59_951, true),
            m(2560, 1440, 120_000, false),
        ];
        assert_eq!(select_mode(&modes, Some((1920, 1080, None))), Some(1));
        assert_eq!(select_mode(&modes, Some((2560, 1440, None))), Some(2));
    }

    #[test]
    fn a_refresh_matches_to_the_whole_hz() {
        let modes = [m(1920, 1080, 59_940, false), m(1920, 1080, 60_000, true), m(1920, 1080, 144_000, false)];
        assert_eq!(select_mode(&modes, Some((1920, 1080, Some(144_000)))), Some(2));
        assert_eq!(select_mode(&modes, Some((1920, 1080, Some(60_000)))), Some(1));
        assert_eq!(select_mode(&modes, Some((1920, 1080, Some(75_000)))), Some(1), "no 75 Hz: as WxH");
    }

    #[test]
    fn an_unknown_size_falls_back_to_auto() {
        let modes = [m(1280, 720, 60_000, false), m(1920, 1080, 60_000, true)];
        assert_eq!(select_mode(&modes, Some((800, 600, None))), Some(1));
    }
}
