//! Draws the HUD's panels, icons and text with wgpu, alone or inside another renderer's pass.

pub mod gpu;
pub mod panel;
pub mod quad;
pub mod snapshot;
pub mod text;
pub mod texture;

use crate::tone::{Look, Tone};
use std::collections::HashMap;

use spatil_config::{ShellConfig, parse_hex_color};
use panel::{PanelInstance, PanelPipeline, PanelUniform};
use quad::{QuadPass, QuadUniform, TrayQuad, hud_mvp, projected_mvp};
use text::{AtlasEntry, GlyphInstance, TextPipeline, TextRun, TextUniform};
use texture::TexturedQuad;

/// A stretch of the base layer: [panels, quads, runs] from `start` to `end`, drawn in that
/// order under `clip` (logical px) when it has one.
#[derive(Debug, Clone, PartialEq)]
pub struct HudSegment {
    pub clip: Option<[f32; 4]>,
    pub start: [usize; 3],
    pub end: [usize; 3],
}

/// What the HUD draws in a frame.
#[derive(Default)]
pub struct HudContents {
    pub panels: Vec<PanelInstance>,
    pub overlay_panels: Vec<PanelInstance>,
    pub text_runs: Vec<TextRun>,
    pub overlay_runs: Vec<TextRun>,
    pub segments: Vec<HudSegment>,
    pub tray_layout: Vec<TrayQuad>,
}

pub struct HudRenderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub width: u32,
    pub height: u32,
    /// HUD pixels per logical pixel; every HUD producer stays logical.
    pub scale: f32,
    /// The menu surfaces' highlight and fill.
    pub accent: [f32; 4],
    pub body: [f32; 4],
    pub quads: QuadPass,
    pub tray_icons: HashMap<String, TexturedQuad>,
    pub tray_layout: Vec<TrayQuad>,
    panel_pipeline: PanelPipeline,
    /// HUD drawn in two layers, each panels-then-text: the card below, tooltip and menus above.
    pub panels: Vec<PanelInstance>,
    pub overlay_panels: Vec<PanelInstance>,
    text_pipeline: TextPipeline,
    pub text_runs: Vec<TextRun>,
    pub overlay_runs: Vec<TextRun>,
    font: String,
    text_glyphs: Vec<GlyphInstance>,
    /// Glyph counts (mask, colour) per drawn base-layer segment, then the overlay's.
    text_spans: Vec<(u32, u32)>,
    /// The base layer in z-order: each segment draws its panels, then quads, then text, under
    /// its own scissor. Items no segment claims draw unclipped in their own order.
    pub segments: Vec<HudSegment>,
    /// The segments this frame draws, gaps filled in (`shape`).
    drawn_segments: Vec<HudSegment>,
    /// Only `render` needs one; inside another renderer's pass the HUD ignores depth.
    depth: Option<wgpu::TextureView>,
    /// A copy of every icon uploaded, by key, once `keep_icon_pixels` asks for it.
    pub icon_pixels: Option<HashMap<String, (u32, u32, Vec<u8>)>>,
    /// Icons are stored as RGBA, for WebGL2, which samples BGRA textures as black.
    pub rgba_icons: bool,
}

/// How light the line between two parts of a menu is.
const RULE: f32 = 0.09;

/// Between an icon's key and which of its copies one is.
const AGAIN: char = '\u{1}';

impl HudRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        (width, height): (u32, u32),
        scale: f32,
        shell: &ShellConfig,
    ) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            width,
            height,
            scale,
            accent: parse_hex_color(&shell.accent),
            body: parse_hex_color(&shell.orb_color),
            quads: QuadPass::new(device, format),
            tray_icons: HashMap::new(),
            tray_layout: Vec::new(),
            panel_pipeline: PanelPipeline::new(device, format),
            panels: Vec::new(),
            overlay_panels: Vec::new(),
            text_pipeline: TextPipeline::new(device, format),
            text_runs: Vec::new(),
            overlay_runs: Vec::new(),
            font: shell.font.clone(),
            text_glyphs: Vec::new(),
            text_spans: Vec::new(),
            segments: Vec::new(),
            drawn_segments: Vec::new(),
            depth: None,
            icon_pixels: None,
            rgba_icons: false,
        }
    }

    /// With no surface, for snapshots.
    pub fn headless(size: (u32, u32), scale: f32, shell: &ShellConfig) -> Result<Self, String> {
        let (_, device, queue) = gpu::headless(|_| wgpu::Features::empty())?;
        Ok(Self::new(&device, &queue, snapshot::FORMAT, size, scale, shell))
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.width = width;
            self.height = height;
            self.depth = None;
        }
    }

    /// The base layer's segments with every gap between them filled by an unclipped one.
    fn fill_segments(&self) -> Vec<HudSegment> {
        let lens = [self.panels.len(), self.tray_layout.len(), self.text_runs.len()];
        let mut out = Vec::new();
        let mut cursor = [0usize; 3];
        let clamp = |v: [usize; 3]| [v[0].min(lens[0]), v[1].min(lens[1]), v[2].min(lens[2])];
        for seg in &self.segments {
            let (start, end) = (clamp(seg.start), clamp(seg.end));
            if (0..3).any(|i| start[i] > cursor[i]) {
                out.push(HudSegment { clip: None, start: cursor, end: [start[0].max(cursor[0]), start[1].max(cursor[1]), start[2].max(cursor[2])] });
            }
            let start = [start[0].max(cursor[0]), start[1].max(cursor[1]), start[2].max(cursor[2])];
            let end = [end[0].max(start[0]), end[1].max(start[1]), end[2].max(start[2])];
            out.push(HudSegment { clip: seg.clip, start, end });
            cursor = end;
        }
        if (0..3).any(|i| lens[i] > cursor[i]) {
            out.push(HudSegment { clip: None, start: cursor, end: lens });
        }
        out
    }

    /// Shapes this frame's text into atlas glyphs, per segment.
    pub fn shape(&mut self) {
        self.text_glyphs.clear();
        self.text_spans.clear();
        self.drawn_segments = self.fill_segments();
        if (self.text_runs.is_empty() && self.overlay_runs.is_empty()) || !crate::text::fonts_ready() {
            return;
        }
        let base = std::mem::take(&mut self.text_runs);
        let overlay = std::mem::take(&mut self.overlay_runs);
        let segments = self.drawn_segments.clone();
        for attempt in 0..2 {
            let resets = self.text_pipeline.atlas.resets();
            let mut groups: Vec<(Vec<GlyphInstance>, Vec<GlyphInstance>)> =
                segments.iter().map(|seg| self.collect_glyphs(&base[seg.start[2]..seg.end[2]])).collect();
            groups.push(self.collect_glyphs(&overlay));
            // A reset mid-build repacks the atlas under UVs already collected,
            // so the whole frame has to be rebuilt against the cleared atlas.
            if self.text_pipeline.atlas.resets() == resets {
                for (mask, color) in groups {
                    self.text_spans.push((mask.len() as u32, color.len() as u32));
                    self.text_glyphs.extend(mask);
                    self.text_glyphs.extend(color);
                }
                break;
            }
            if attempt == 1 {
                tracing::warn!("text exceeds the glyph atlas in a single frame; dropping it");
            }
        }
        self.text_runs = base;
        self.overlay_runs = overlay;
    }

    /// Shapes `runs` into (mask glyphs, colour glyphs); the two need different atlas views.
    fn collect_glyphs(&mut self, runs: &[TextRun]) -> (Vec<GlyphInstance>, Vec<GlyphInstance>) {
        let font = std::mem::take(&mut self.font);
        let mut mask: Vec<GlyphInstance> = Vec::new();
        let mut colored: Vec<GlyphInstance> = Vec::new();
        for run in runs {
            if run.text.is_empty() || run.color[3] <= 0.0 {
                continue;
            }
            let k = self.scale;
            let shaped = crate::text::shape_tracked(&run.text, &font, run.size * k, run.weight, run.tracking * k);
            let origin_x = (run.x * k).round();
            let baseline = (run.y * k + shaped.ascent).round();
            for glyph in &shaped.glyphs {
                let Some(entry) = self.atlas_entry(glyph.key) else {
                    continue;
                };
                let instance = GlyphInstance {
                    rect: [
                        origin_x + glyph.x as f32 + entry.left as f32,
                        baseline + glyph.y as f32 - entry.top as f32,
                        entry.width as f32,
                        entry.height as f32,
                    ],
                    uv: entry.uv,
                    color: if entry.color {
                        [1.0, 1.0, 1.0, run.color[3]]
                    } else {
                        run.color
                    },
                };
                if entry.color {
                    colored.push(instance);
                } else {
                    mask.push(instance);
                }
            }
        }
        self.font = font;
        (mask, colored)
    }

    fn atlas_entry(&mut self, key: cosmic_text::CacheKey) -> Option<AtlasEntry> {
        if let Some(entry) = self.text_pipeline.atlas.get(&key) {
            return Some(*entry);
        }
        let image = crate::text::rasterize(key)?;
        self.text_pipeline.insert(&self.queue, key, &image);
        self.text_pipeline.atlas.get(&key).copied()
    }

    pub fn text_report(&self) -> (usize, usize, u64, bool) {
        (
            self.text_glyphs.len(),
            self.text_pipeline.atlas.len(),
            self.text_pipeline.atlas.resets(),
            crate::text::fonts_ready(),
        )
    }

    pub fn keep_icon_pixels(&mut self) {
        self.icon_pixels.get_or_insert_with(HashMap::new);
    }

    pub fn upload_tray_icon(&mut self, key: String, width: u32, height: u32, bgra: &[u8]) {
        if let Some(pixels) = &mut self.icon_pixels {
            pixels.insert(key.clone(), (width, height, bgra.to_vec()));
        }
        let quad = if self.rgba_icons {
            let rgba: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
            TexturedQuad::from_rgba(&self.device, &self.queue, &self.quads.bind_group_layout, width, height, &rgba, true)
        } else {
            self.quads.texture(&self.device, &self.queue, width, height, width * 4, bgra, true)
        };
        self.remove_tray_icon(&key);
        self.tray_icons.insert(key, quad);
    }

    /// A picture that is on the GPU already, drawn by its key like an icon.
    pub fn place_picture(&mut self, key: String, texture: wgpu::Texture) {
        let (width, height) = (texture.width(), texture.height());
        let quad = TexturedQuad::from_wgpu_texture(&self.device, &self.quads.bind_group_layout, texture, width, height, [1.0, 1.0], true);
        self.remove_tray_icon(&key);
        self.tray_icons.insert(key, quad);
    }

    pub fn remove_tray_icon(&mut self, key: &str) {
        self.tray_icons.remove(key);
        self.tray_icons.retain(|other, _| other.strip_prefix(key).is_none_or(|end| !end.starts_with(AGAIN)));
    }

    /// How often the icon `key` is in this frame already, its copies being `key`, `mark` and a number.
    pub(crate) fn placed(&self, key: &str, mark: char) -> usize {
        let copy = |quad: &&TrayQuad| quad.key.strip_prefix(key).is_some_and(|end| end.is_empty() || end.starts_with(mark));
        self.tray_layout.iter().filter(copy).count()
    }

    /// The key under which an uploaded icon can be drawn in one more place this frame: a quad of
    /// its own over the same texture.
    pub(crate) fn icon_again(&mut self, key: &str) -> String {
        let nth = self.placed(key, AGAIN);
        if nth == 0 {
            return key.to_string();
        }
        let again = format!("{key}{AGAIN}{nth}");
        if !self.tray_icons.contains_key(&again)
            && let Some(first) = self.tray_icons.get(key)
        {
            let (texture, width, height) = (first.texture.clone(), first.width, first.height);
            let quad = TexturedQuad::from_wgpu_texture(&self.device, &self.quads.bind_group_layout, texture, width, height, first.uv_scale, first.has_alpha);
            if let Some(pixels) = &mut self.icon_pixels
                && let Some(same) = pixels.get(key).cloned()
            {
                pixels.insert(again.clone(), same);
            }
            self.tray_icons.insert(again.clone(), quad);
        }
        again
    }

    /// Puts `contents` in place of what it draws, and returns that.
    pub fn swap_contents(&mut self, contents: HudContents) -> HudContents {
        use std::mem::replace;
        HudContents {
            panels: replace(&mut self.panels, contents.panels),
            overlay_panels: replace(&mut self.overlay_panels, contents.overlay_panels),
            text_runs: replace(&mut self.text_runs, contents.text_runs),
            overlay_runs: replace(&mut self.overlay_runs, contents.overlay_runs),
            segments: replace(&mut self.segments, contents.segments),
            tray_layout: replace(&mut self.tray_layout, contents.tray_layout),
        }
    }

    pub fn has_tray_icon(&self, key: &str) -> bool {
        self.tray_icons.contains_key(key)
    }

    fn screen(&self) -> (f32, f32) {
        (self.width.max(1) as f32, self.height.max(1) as f32)
    }

    /// The icons placed this frame that have a texture, by their index in the layout.
    fn placed_icons(&self) -> impl Iterator<Item = (usize, &TrayQuad, &TexturedQuad)> {
        self.tray_layout
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| Some((index, entry, self.tray_icons.get(&entry.key)?)))
    }

    pub fn icon_count(&self) -> usize {
        self.placed_icons().count()
    }

    /// Nothing has been asked for.
    pub fn is_empty(&self) -> bool {
        self.panel_count() == 0 && self.text_runs.is_empty() && self.overlay_runs.is_empty() && self.icon_count() == 0
    }

    pub fn panel_count(&self) -> usize {
        self.panels.len() + self.overlay_panels.len()
    }

    pub fn glyph_count(&self) -> usize {
        self.text_glyphs.len()
    }

    /// Uploads this frame's icons, panels and glyphs; call after `shape`, before `draw`.
    pub fn upload(&mut self) {
        let (screen_w, screen_h) = self.screen();
        let k = self.scale;
        for (_, entry, quad) in self.placed_icons() {
            let mvp = match entry.corners {
                Some(corners) => projected_mvp(corners.map(|c| [c[0] * k, c[1] * k]), screen_w, screen_h),
                None => hud_mvp(entry.rect.map(|v| v * k), screen_w, screen_h),
            };
            self.queue.write_buffer(&quad.uniform_buffer, 0, bytemuck::cast_slice(&[QuadUniform::flat(mvp, quad, entry.alpha)]));
        }

        if self.panel_count() > 0 {
            let (accent, body) = (self.accent, self.body);
            // The shader lights it from above by this much.
            let (fill, rule) = if Look::worn().more { (Tone::Card.rgba().map(|c| c / 1.18), 0.3) } else { (body, RULE) };
            self.queue.write_buffer(
                &self.panel_pipeline.uniform_buffer,
                0,
                bytemuck::cast_slice(&[PanelUniform {
                    screen: [screen_w, screen_h, k, rule],
                    fill: [fill[0], fill[1], fill[2], 0.97],
                    notch: [accent[0], accent[1], accent[2], 1.0],
                    tint: [accent[0], accent[1], accent[2], 0.16],
                }]),
            );
            let panels: Vec<PanelInstance> = self.panels.iter().chain(&self.overlay_panels).map(|p| p.scaled(k)).collect();
            self.panel_pipeline.upload(&self.device, &self.queue, &panels);
        }

        if !self.text_glyphs.is_empty() {
            for (buffer, colour) in [(&self.text_pipeline.uniform_buffer, 0.0), (&self.text_pipeline.color_uniform_buffer, 1.0)] {
                self.queue.write_buffer(buffer, 0, bytemuck::cast_slice(&[TextUniform { screen: [screen_w, screen_h, colour, 0.0] }]));
            }
            self.text_pipeline.upload(&self.device, &self.queue, &self.text_glyphs);
        }
    }

    /// Encodes the base layer's segments, then the overlay, into `pass`.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        let mut glyph_start = 0u32;
        for (i, seg) in self.drawn_segments.iter().enumerate() {
            self.set_clip(pass, seg.clip);
            self.draw_panels(pass, seg.start[0] as u32..seg.end[0] as u32);
            self.draw_icons(pass, seg.start[1]..seg.end[1]);
            if let Some(&(mask, color)) = self.text_spans.get(i) {
                self.draw_text(pass, glyph_start, mask, color);
                glyph_start += mask + color;
            }
        }
        self.set_clip(pass, None);
        self.draw_panels(pass, self.panels.len() as u32..self.panel_count() as u32);
        if let Some(&(mask, color)) = self.text_spans.get(self.drawn_segments.len()) {
            self.draw_text(pass, glyph_start, mask, color);
        }
    }

    /// A whole frame of nothing but the HUD, over `clear`.
    pub fn render(&mut self, view: &wgpu::TextureView, clear: [f32; 4]) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("HUD Encoder") });
        self.shape();
        self.upload();
        let depth = self.depth.get_or_insert_with(|| gpu::create_depth_view(&self.device, self.width, self.height)).clone();
        {
            let mut pass = gpu::begin_pass(&mut encoder, "HUD Pass", view, &depth, clear);
            self.draw(&mut pass);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
    }

    fn set_clip(&self, pass: &mut wgpu::RenderPass<'_>, rect: Option<[f32; 4]>) {
        let (width, height) = (self.width, self.height);
        let Some(c) = rect else {
            pass.set_scissor_rect(0, 0, width, height);
            return;
        };
        let k = self.scale;
        let x0 = (c[0] * k).floor().clamp(0.0, width as f32) as u32;
        let y0 = (c[1] * k).floor().clamp(0.0, height as f32) as u32;
        let x1 = ((c[0] + c[2]) * k).ceil().clamp(0.0, width as f32) as u32;
        let y1 = ((c[1] + c[3]) * k).ceil().clamp(0.0, height as f32) as u32;
        pass.set_scissor_rect(x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0));
    }

    fn draw_panels(&self, pass: &mut wgpu::RenderPass<'_>, range: std::ops::Range<u32>) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.panel_pipeline.pipeline);
        pass.set_bind_group(0, &self.panel_pipeline.uniform_bind_group, &[]);
        pass.set_vertex_buffer(0, self.panel_pipeline.instances.slice(..));
        pass.draw(0..6, range);
    }

    fn draw_icons(&self, pass: &mut wgpu::RenderPass<'_>, range: std::ops::Range<usize>) {
        let mut icons = self.placed_icons().filter(|(index, ..)| range.contains(index)).peekable();
        if icons.peek().is_none() {
            return;
        }
        pass.set_pipeline(&self.quads.pipeline);
        self.quads.bind(pass);
        for (_, _, quad) in icons {
            self.quads.draw(pass, 0, &quad.bind_group);
        }
    }

    fn draw_text(&self, pass: &mut wgpu::RenderPass<'_>, start: u32, mask: u32, color: u32) {
        if mask + color == 0 {
            return;
        }
        pass.set_pipeline(&self.text_pipeline.pipeline);
        pass.set_vertex_buffer(0, self.text_pipeline.instances.slice(..));
        if mask > 0 {
            pass.set_bind_group(0, &self.text_pipeline.mask_bind_group, &[]);
            pass.draw(0..6, start..start + mask);
        }
        if color > 0 {
            pass.set_bind_group(0, &self.text_pipeline.color_bind_group, &[]);
            pass.draw(0..6, start + mask..start + mask + color);
        }
    }
}
