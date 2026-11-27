//! A record of every rect the HUD drew, by id, for the fidelity harness (`--fixture design`).

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct LayoutEntry {
    pub id: String,
    pub kind: &'static str,
    pub rect: [f32; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracking: Option<f32>,
}

#[derive(Default)]
pub struct HudLog {
    pub enabled: bool,
    pub entries: Vec<LayoutEntry>,
}

/// Linear RGBA back to the design's `#RRGGBB`.
pub fn hex(linear: [f32; 4]) -> String {
    let c = |v: f32| {
        let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    format!("#{:02X}{:02X}{:02X}", c(linear[0]), c(linear[1]), c(linear[2]))
}

impl HudLog {
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn push(&mut self, entry: LayoutEntry) {
        if self.enabled {
            self.entries.push(entry);
        }
    }

    pub fn shape(&mut self, id: impl Into<String>, kind: &'static str, rect: [f32; 4], color: Option<[f32; 4]>, radius: f32) {
        if !self.enabled {
            return;
        }
        self.push(LayoutEntry {
            id: id.into(),
            kind,
            rect,
            color: color.map(hex),
            radius: Some(radius),
            text: None,
            font_size: None,
            font_weight: None,
            tracking: None,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, id: impl Into<String>, text: &str, rect: [f32; 4], color: [f32; 4], size: f32, weight: u16, tracking: f32) {
        if !self.enabled {
            return;
        }
        self.push(LayoutEntry {
            id: id.into(),
            kind: "text",
            rect,
            color: Some(hex(color)),
            radius: None,
            text: Some(text.to_string()),
            font_size: Some(size),
            font_weight: Some(weight),
            tracking: Some(tracking),
        });
    }

    pub fn json(&self) -> String {
        serde_json::to_string_pretty(&self.entries).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse_hex_color;

    #[test]
    fn design_hexes_survive_the_round_trip_through_linear() {
        for h in ["#171B22", "#1D2128", "#4A90E2", "#9AA3AF", "#F2F4F8", "#3F4349", "#0F1216"] {
            assert_eq!(hex(parse_hex_color(h)), h);
        }
    }
}
