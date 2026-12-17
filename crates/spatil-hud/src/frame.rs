//! One HUD frame as data: what the shell committed, to draw again elsewhere.

use serde::{Deserialize, Serialize};

use crate::render::panel::PanelInstance;
use crate::render::quad::TrayQuad;
use crate::render::text::TextRun;
use crate::render::{HudRenderer, HudSegment};

const PANEL_FLOATS: usize = std::mem::size_of::<PanelInstance>() / 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HudFrame {
    /// Device pixels, and device pixels per logical pixel.
    pub size: [u32; 2],
    pub scale: f32,
    pub accent: [f32; 4],
    pub body: [f32; 4],
    pub clear: [f32; 4],
    pub panels: Vec<f32>,
    pub overlay_panels: Vec<f32>,
    pub runs: Vec<Text>,
    pub overlay_runs: Vec<Text>,
    pub segments: Vec<Segment>,
    pub quads: Vec<Quad>,
    pub icons: Vec<Icon>,
    /// The orb's uniform as floats, when the orb is drawn.
    pub orb: Option<Vec<f32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Text {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub weight: u16,
    pub color: [f32; 4],
    pub tracking: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    pub clip: Option<[f32; 4]>,
    pub start: [usize; 3],
    pub end: [usize; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quad {
    pub key: String,
    pub rect: [f32; 4],
    pub alpha: f32,
    pub corners: Option<[[f32; 2]; 4]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Icon {
    pub key: String,
    pub width: u32,
    pub height: u32,
    /// BGRA, base64.
    pub bgra: String,
}

impl HudFrame {
    /// The HUD as it stands; its icons need `HudRenderer::keep_icon_pixels` from the start.
    pub fn capture(hud: &HudRenderer, clear: [f32; 4], orb: Option<Vec<f32>>) -> Self {
        let mut icons: Vec<Icon> = Vec::new();
        for quad in &hud.tray_layout {
            if icons.iter().any(|i| i.key == quad.key) {
                continue;
            }
            if let Some((width, height, bgra)) = hud.icon_pixels.as_ref().and_then(|p| p.get(&quad.key)) {
                icons.push(Icon { key: quad.key.clone(), width: *width, height: *height, bgra: base64_encode(bgra) });
            }
        }
        Self {
            size: [hud.width, hud.height],
            scale: hud.scale,
            accent: hud.accent,
            body: hud.body,
            clear,
            panels: bytemuck::cast_slice(&hud.panels).to_vec(),
            overlay_panels: bytemuck::cast_slice(&hud.overlay_panels).to_vec(),
            runs: hud.text_runs.iter().map(Text::from).collect(),
            overlay_runs: hud.overlay_runs.iter().map(Text::from).collect(),
            segments: hud.segments.iter().map(|s| Segment { clip: s.clip, start: s.start, end: s.end }).collect(),
            quads: hud
                .tray_layout
                .iter()
                .map(|q| Quad { key: q.key.clone(), rect: q.rect, alpha: q.alpha, corners: q.corners })
                .collect(),
            icons,
            orb,
        }
    }

    /// Replaces the HUD's contents with this frame's, uploading its icons.
    pub fn apply(&self, hud: &mut HudRenderer) {
        let panels = |floats: &[f32]| -> Vec<PanelInstance> {
            floats.chunks_exact(PANEL_FLOATS).map(|c| *bytemuck::from_bytes(bytemuck::cast_slice(c))).collect()
        };
        hud.scale = self.scale;
        hud.accent = self.accent;
        hud.body = self.body;
        hud.panels = panels(&self.panels);
        hud.overlay_panels = panels(&self.overlay_panels);
        hud.text_runs = self.runs.iter().map(TextRun::from).collect();
        hud.overlay_runs = self.overlay_runs.iter().map(TextRun::from).collect();
        hud.segments = self.segments.iter().map(|s| HudSegment { clip: s.clip, start: s.start, end: s.end }).collect();
        hud.tray_layout = self
            .quads
            .iter()
            .map(|q| TrayQuad { key: q.key.clone(), rect: q.rect, alpha: q.alpha, corners: q.corners })
            .collect();
        for icon in &self.icons {
            if let Some(bgra) = base64_decode(&icon.bgra) {
                hud.upload_tray_icon(icon.key.clone(), icon.width, icon.height, &bgra);
            }
        }
    }
}

impl From<&TextRun> for Text {
    fn from(r: &TextRun) -> Self {
        Self { text: r.text.clone(), x: r.x, y: r.y, size: r.size, weight: r.weight, color: r.color, tracking: r.tracking }
    }
}

impl From<&Text> for TextRun {
    fn from(t: &Text) -> Self {
        Self { text: t.text.clone(), x: t.x, y: t.y, size: t.size, weight: t.weight, color: t.color, tracking: t.tracking }
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| B64.iter().position(|&b| b == c).map(|p| p as u32);
    let bytes = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= value(c)? << (18 - 6 * i);
        }
        for i in 0..chunk.len().saturating_sub(1) {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "tests/frame.rs"]
mod tests;
