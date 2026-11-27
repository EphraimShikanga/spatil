//! One frame of HUD drawing in logical pixels: plates, text boxes, icons, and their layout record.

use crate::renderer::hud::TrayQuad;
use crate::renderer::panel::PanelInstance;
use crate::renderer::text::TextRun;
use crate::shell::card::with_alpha;
use crate::shell::hudlog::{HudLog, LayoutEntry, hex};
use crate::state::SpatilState;

pub struct Canvas {
    pub font: String,
    pub alpha: f32,
    panels: Vec<PanelInstance>,
    runs: Vec<TextRun>,
    icons: Vec<(String, [f32; 4], f32)>,
    pixmaps: Vec<TrayQuad>,
    log: HudLog,
    /// The scissored stretch: its rect, and where it starts and ends in each list.
    clip: Option<([f32; 4], [usize; 3], Option<[usize; 3]>)>,
}

impl Canvas {
    pub fn new(font: &str, logging: bool) -> Self {
        Self {
            font: font.to_string(),
            alpha: 1.0,
            panels: Vec::new(),
            runs: Vec::new(),
            icons: Vec::new(),
            pixmaps: Vec::new(),
            log: HudLog { enabled: logging, entries: Vec::new() },
            clip: None,
        }
    }

    fn marks(&self) -> [usize; 3] {
        [self.panels.len(), self.icons.len(), self.runs.len()]
    }

    /// Everything drawn until `end_clip` is cut to `rect`: a list scrolling inside the card.
    /// Pixmaps are not clipped; tray icons never sit in a scrolling list.
    pub fn begin_clip(&mut self, rect: [f32; 4]) {
        self.clip = Some((rect, self.marks(), None));
    }

    pub fn end_clip(&mut self) {
        let marks = self.marks();
        if let Some((_, _, end)) = self.clip.as_mut() {
            *end = Some(marks);
        }
    }

    pub fn plate(&mut self, id: &str, rect: [f32; 4], radius: f32, color: [f32; 4]) {
        self.panels.push(PanelInstance::fill(rect, radius, with_alpha(color, self.alpha)));
        self.log.shape(id, "plate", rect, Some(color), radius);
    }

    pub fn panel(&mut self, id: &str, kind: &'static str, panel: PanelInstance, color: Option<[f32; 4]>) {
        let mut panel = panel;
        panel.color[3] *= self.alpha;
        self.log.shape(id, kind, panel.rect, color, panel.params[0]);
        self.panels.push(panel);
    }

    /// An area that answers the pointer but draws nothing.
    pub fn hit(&mut self, id: &str, rect: [f32; 4]) {
        self.log.shape(id, "hit", rect, None, 0.0);
    }

    pub fn record(&mut self, entry: LayoutEntry) {
        if self.log.enabled {
            self.log.entries.push(entry);
        }
    }

    /// One line of text whose CSS text box starts at (`x`, `top`); returns its width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, id: &str, text: &str, x: f32, top: f32, size: f32, weight: u16, tracking: f32, color: [f32; 4]) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let (h, base) = crate::text::css_box(&self.font, size, weight);
        let (ascent, _) = crate::text::metrics(&self.font, size, weight);
        let w = crate::text::measure_tracked(text, &self.font, size, weight, tracking);
        self.runs.push(TextRun {
            text: text.to_string(),
            x,
            y: top + base - ascent,
            size,
            weight,
            color: with_alpha(color, self.alpha),
            tracking,
        });
        self.log.text(id, text, [x, top, w, h], color, size, weight, tracking);
        w
    }

    pub fn measure(&self, text: &str, size: f32, weight: u16, tracking: f32) -> f32 {
        crate::text::measure_tracked(text, &self.font, size, weight, tracking)
    }

    /// A design icon by name, its top-left at (`x`, `y`), at its own size.
    pub fn icon(&mut self, id: &str, name: &str, x: f32, y: f32) {
        let (w, h) = crate::shell::icons::size(name).unwrap_or((0.0, 0.0));
        let rect = [x, y, w, h];
        self.icons.push((name.to_string(), rect, self.alpha));
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// An application-supplied pixmap (tray icons), already uploaded under `key`.
    pub fn pixmap(&mut self, id: &str, key: &str, rect: [f32; 4]) {
        self.pixmaps.push(TrayQuad { key: key.to_string(), rect, alpha: self.alpha });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    pub fn entries(&self) -> &[LayoutEntry] {
        &self.log.entries
    }
}

impl SpatilState {
    /// Hands a canvas to this frame's HUD base layer, uploading icons new to this scale.
    pub fn commit_canvas(&mut self, canvas: Canvas) {
        let scale = self.wgpu_state.hud_scale;
        let base = [
            self.wgpu_state.panels.len(),
            self.wgpu_state.tray_layout.len(),
            self.wgpu_state.text_runs.len(),
        ];
        if let Some((rect, start, end)) = canvas.clip {
            let end = end.unwrap_or([canvas.panels.len(), canvas.icons.len(), canvas.runs.len()]);
            self.wgpu_state.hud_clip = Some(crate::renderer::HudClip {
                rect,
                panels: (base[0] + start[0], base[0] + end[0]),
                quads: (base[1] + start[1], base[1] + end[1]),
                runs: (base[2] + start[2], base[2] + end[2]),
            });
        }
        for (name, rect, alpha) in canvas.icons {
            let key = crate::shell::icons::key(&name, scale);
            if !self.wgpu_state.has_tray_icon(&key) {
                let Some(icon) = crate::shell::icons::markup(&name).and_then(|svg| crate::shell::icons::rasterize(svg, scale))
                else {
                    tracing::warn!("no design icon called {name:?}");
                    continue;
                };
                self.wgpu_state.upload_tray_icon(key.clone(), icon.width, icon.height, &icon.bgra);
            }
            self.wgpu_state.tray_layout.push(TrayQuad { key, rect, alpha });
        }
        self.wgpu_state.tray_layout.extend(canvas.pixmaps);
        self.wgpu_state.panels.extend(canvas.panels);
        self.wgpu_state.text_runs.extend(canvas.runs);
        if self.hud_log.enabled {
            self.hud_log.entries.extend(canvas.log.entries);
        }
    }
}

/// `#RRGGBB` of a linear colour, for tests and the layout record.
pub fn hex_of(linear: [f32; 4]) -> String {
    hex(linear)
}
