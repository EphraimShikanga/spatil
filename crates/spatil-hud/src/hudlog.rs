//! A record of every rect the HUD drew, by id, for the fidelity harness (`--fixture design`).

pub use record::HudLog;

/// Linear RGBA back to the design's `#RRGGBB`.
pub fn hex(linear: [f32; 4]) -> String {
    let c = |v: f32| {
        let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    format!("#{:02X}{:02X}{:02X}", c(linear[0]), c(linear[1]), c(linear[2]))
}

#[cfg(feature = "design-fixture")]
mod record {
    use serde::Serialize;

    #[derive(Debug, Clone, Serialize)]
    struct LayoutEntry {
        id: String,
        kind: &'static str,
        rect: [f32; 4],
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        radius: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        font_size: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        font_weight: Option<u16>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tracking: Option<f32>,
    }

    #[derive(Default)]
    pub struct HudLog {
        enabled: bool,
        entries: Vec<LayoutEntry>,
    }

    impl HudLog {
        pub fn new(enabled: bool) -> Self {
            Self { enabled, entries: Vec::new() }
        }

        pub fn enabled(&self) -> bool {
            self.enabled
        }

        pub fn enable(&mut self, enabled: bool) {
            self.enabled = enabled;
        }

        pub fn forget(&mut self, id: &str) {
            self.entries.retain(|e| e.id != id);
        }

        pub fn len(&self) -> usize {
            self.entries.len()
        }

        /// Of what was added since there were `from`, keeps only what is in sight.
        pub fn keep_in(&mut self, from: usize, sight: [f32; 4]) {
            let mut i = 0;
            self.entries.retain(|entry| {
                i += 1;
                i <= from || crate::widgets::overlap(entry.rect, sight).is_some()
            });
        }

        pub fn append(&mut self, other: HudLog) {
            if self.enabled {
                self.entries.extend(other.entries);
            }
        }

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
                color: color.map(super::hex),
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
                color: Some(super::hex(color)),
                radius: None,
                text: Some(text.to_string()),
                font_size: Some(size),
                font_weight: Some(weight & !(crate::text::ITALIC | crate::text::TABULAR)),
                tracking: Some(tracking),
            });
        }

        pub fn json(&self) -> String {
            serde_json::to_string_pretty(&self.entries).unwrap_or_default()
        }
    }
}

#[cfg(not(feature = "design-fixture"))]
mod record {
    /// Records nothing.
    #[derive(Default)]
    pub struct HudLog(());

    impl HudLog {
        pub fn new(_enabled: bool) -> Self {
            Self(())
        }

        pub fn enabled(&self) -> bool {
            false
        }

        pub fn forget(&mut self, _id: &str) {}

        pub fn len(&self) -> usize {
            0
        }

        pub fn keep_in(&mut self, _from: usize, _sight: [f32; 4]) {}

        pub fn append(&mut self, _other: HudLog) {}

        pub fn shape(&mut self, _id: impl Into<String>, _kind: &'static str, _rect: [f32; 4], _color: Option<[f32; 4]>, _radius: f32) {}

        #[allow(clippy::too_many_arguments)]
        pub fn text(&mut self, _id: impl Into<String>, _text: &str, _rect: [f32; 4], _color: [f32; 4], _size: f32, _weight: u16, _tracking: f32) {}
    }
}

#[cfg(test)]
#[path = "tests/hudlog.rs"]
mod tests;
