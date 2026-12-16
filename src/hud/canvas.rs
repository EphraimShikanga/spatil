//! One frame of HUD drawing in logical pixels: plates, text boxes, icons, and their layout record.

use crate::renderer::hud::TrayQuad;
use crate::renderer::panel::PanelInstance;
use crate::renderer::text::TextRun;
use crate::familiar::card::with_alpha;
use crate::hud::hudlog::HudLog;
use crate::state::SpatilState;

/// One design icon placed this frame.
#[derive(Debug, Clone, PartialEq)]
pub struct IconDraw {
    pub name: String,
    pub rect: [f32; 4],
    pub alpha: f32,
    /// Colour substitutions in the markup (`currentColor` included), for state colours.
    pub recolor: Vec<(String, String)>,
    /// Drawn at `rect`'s size (`preserveAspectRatio` meet) rather than its own.
    pub fit: bool,
    /// Screen corners (TL, TR, BR, BL) when the icon lies in a CSS 3D plane.
    pub corners: Option<[[f32; 2]; 4]>,
    /// Markup built at runtime (a diagram), in place of a named asset.
    pub markup: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A tag's plate: CSS padding, height and radius around an inline run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tag {
    pub fill: [f32; 4],
    pub pad: f32,
    pub height: f32,
    pub radius: f32,
}

/// One run of an inline flow.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// Logged under this id; `None` logs under the flow's own id.
    pub id: Option<String>,
    pub text: String,
    pub weight: u16,
    pub color: [f32; 4],
    pub underline: bool,
    pub tag: Option<Tag>,
}

impl Run {
    pub fn text(text: impl Into<String>, weight: u16, color: [f32; 4]) -> Self {
        Self { id: None, text: text.into(), weight, color, underline: false, tag: None }
    }

    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn tag(mut self, tag: Tag) -> Self {
        self.tag = Some(tag);
        self
    }
}

/// A placed piece of a flow: one run's text on one line.
#[derive(Debug, Clone, PartialEq)]
pub struct Fragment {
    pub run: usize,
    pub text: String,
    pub x: f32,
    pub line: usize,
    /// Width with the trailing spaces a following piece needs, and without them at a line end.
    pub width: f32,
}

/// Lays `runs` out as Chrome flows inline text: break opportunities after spaces, spaces
/// collapsed at a line start and hanging at its end, tags atomic.
pub fn layout_flow(runs: &[Run], font: &str, size: f32, width: f32) -> Vec<Fragment> {
    struct Piece {
        run: usize,
        text: String,
        full: f32,
        trimmed: f32,
        spaces_only: bool,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        if let Some(tag) = run.tag {
            let w = crate::hud::text::measure(&run.text, font, size, run.weight) + tag.pad * 2.0;
            pieces.push(Piece { run: i, text: run.text.clone(), full: w, trimmed: w, spaces_only: false });
            continue;
        }
        let mut token = String::new();
        let mut in_spaces = false;
        let mut push = |token: &mut String| {
            if token.is_empty() {
                return;
            }
            let t = std::mem::take(token);
            let trimmed_text = t.trim_end_matches(' ');
            pieces.push(Piece {
                run: i,
                full: crate::hud::text::measure(&t, font, size, run.weight),
                trimmed: crate::hud::text::measure(trimmed_text, font, size, run.weight),
                spaces_only: trimmed_text.is_empty(),
                text: t,
            });
        };
        for ch in run.text.chars() {
            if ch == ' ' {
                in_spaces = true;
            } else if in_spaces {
                push(&mut token);
                in_spaces = false;
            }
            token.push(ch);
        }
        push(&mut token);
    }

    let mut out: Vec<Fragment> = Vec::new();
    let (mut line, mut pen) = (0usize, 0.0f32);
    for piece in pieces {
        if pen > 0.0 && pen + piece.trimmed > width + 0.01 {
            line += 1;
            pen = 0.0;
        }
        if pen == 0.0 && piece.spaces_only {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.run == piece.run && last.line == line && runs[piece.run].tag.is_none() => {
                last.text.push_str(&piece.text);
            }
            _ => out.push(Fragment { run: piece.run, text: piece.text.clone(), x: pen, line, width: 0.0 }),
        }
        pen += piece.full;
    }
    // A fragment's width is measured whole (kerning), trailing spaces hang at a line end.
    let n = out.len();
    for i in 0..n {
        let at_end = i + 1 == n || out[i + 1].line != out[i].line;
        let run = &runs[out[i].run];
        out[i].width = if let Some(tag) = run.tag {
            crate::hud::text::measure(&run.text, font, size, run.weight) + tag.pad * 2.0
        } else if at_end {
            crate::hud::text::measure(out[i].text.trim_end_matches(' '), font, size, run.weight)
        } else {
            crate::hud::text::measure(&out[i].text, font, size, run.weight)
        };
    }
    out
}

/// The axis-aligned bounds of four points.
pub fn bounds(c: &[[f32; 2]; 4]) -> [f32; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in c {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    [x0, y0, x1 - x0, y1 - y0]
}

pub struct Canvas {
    pub font: String,
    pub alpha: f32,
    /// CSS `opacity` on a group over a flat backdrop: colours are drawn composited over it in
    /// sRGB (and logged as declared).
    pub group: Option<(f32, [f32; 4])>,
    panels: Vec<PanelInstance>,
    runs: Vec<TextRun>,
    icons: Vec<IconDraw>,
    pixmaps: Vec<TrayQuad>,
    log: HudLog,
    /// Segment starts in draw order: the scissor each runs under and where it begins in
    /// [panels, icons, runs]. Each segment draws its panels, then icons, then text.
    segments: Vec<(Option<[f32; 4]>, [usize; 3])>,
}

impl Canvas {
    pub fn new(font: &str, logging: bool) -> Self {
        Self {
            font: font.to_string(),
            alpha: 1.0,
            group: None,
            panels: Vec::new(),
            runs: Vec::new(),
            icons: Vec::new(),
            pixmaps: Vec::new(),
            log: HudLog { enabled: logging, entries: Vec::new() },
            segments: Vec::new(),
        }
    }

    fn marks(&self) -> [usize; 3] {
        [self.panels.len(), self.icons.len(), self.runs.len()]
    }

    fn current_clip(&self) -> Option<[f32; 4]> {
        self.segments.last().and_then(|(clip, _)| *clip)
    }

    fn mark(&mut self, clip: Option<[f32; 4]>) {
        let marks = self.marks();
        if self.segments.is_empty() && marks != [0, 0, 0] {
            self.segments.push((None, [0, 0, 0]));
        }
        match self.segments.last_mut() {
            Some(last) if last.1 == marks => last.0 = clip,
            _ => self.segments.push((clip, marks)),
        }
    }

    /// Everything drawn until `end_clip` is cut to `rect` (any number of clips per frame).
    /// Pixmaps are not clipped; tray icons never sit in a scrolling list.
    pub fn begin_clip(&mut self, rect: [f32; 4]) {
        self.mark(Some(rect));
    }

    pub fn end_clip(&mut self) {
        self.mark(None);
    }

    /// Starts a new z-layer: what follows draws over everything drawn so far, text included.
    pub fn layer(&mut self) {
        let clip = self.current_clip();
        self.mark(clip);
        let marks = self.marks();
        if self.segments.last().is_some_and(|(_, m)| *m != marks) {
            self.segments.push((clip, marks));
        }
    }

    /// A colour as this canvas draws it: through the group's opacity, then its own alpha.
    pub fn ink(&self, color: [f32; 4]) -> [f32; 4] {
        let c = match self.group {
            Some((opacity, backdrop)) => {
                let mut m = crate::hud::widgets::mix(backdrop, color, opacity * color[3]);
                m[3] = 1.0;
                m
            }
            None => color,
        };
        with_alpha(c, self.alpha)
    }

    pub fn plate(&mut self, id: &str, rect: [f32; 4], radius: f32, color: [f32; 4]) {
        self.panels.push(PanelInstance::fill(rect, radius, self.ink(color)));
        self.log.shape(id, "plate", rect, Some(color), radius);
    }

    pub fn panel(&mut self, id: &str, kind: &'static str, panel: PanelInstance, color: Option<[f32; 4]>) {
        let mut panel = panel;
        panel.color[3] *= self.alpha;
        self.log.shape(id, kind, panel.rect, color, panel.params[0]);
        self.panels.push(panel);
    }

    /// A hand-built panel (projected, clipped) logged with `rect` (its on-screen bounds).
    pub fn panel_logged(&mut self, id: &str, kind: &'static str, panel: PanelInstance, rect: [f32; 4], color: Option<[f32; 4]>) {
        let mut panel = panel;
        panel.color[3] *= self.alpha;
        self.log.shape(id, kind, rect, color, panel.params[0]);
        self.panels.push(panel);
    }

    /// Logs `rect` under `id` without drawing: for a shape drawn larger than it shows.
    pub fn log_as(&mut self, id: &str, rect: [f32; 4]) {
        self.log.entries.retain(|e| e.id != id);
        self.log.shape(id, "plate", rect, None, 0.0);
    }

    /// An area that answers the pointer but draws nothing.
    pub fn hit(&mut self, id: &str, rect: [f32; 4]) {
        self.log.shape(id, "hit", rect, None, 0.0);
    }

    /// One line of text whose CSS text box starts at (`x`, `top`); returns its width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, id: &str, text: &str, x: f32, top: f32, size: f32, weight: u16, tracking: f32, color: [f32; 4]) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let (h, base) = crate::hud::text::css_box(&self.font, size, weight);
        let (ascent, _) = crate::hud::text::metrics(&self.font, size, weight);
        let w = crate::hud::text::measure_tracked(text, &self.font, size, weight, tracking);
        self.runs.push(TextRun {
            text: text.to_string(),
            x,
            y: top + base - ascent,
            size,
            weight,
            color: self.ink(color),
            tracking,
        });
        self.log.text(id, text, [x, top, w, h], color, size, weight, tracking);
        w
    }

    pub fn measure(&self, text: &str, size: f32, weight: u16, tracking: f32) -> f32 {
        crate::hud::text::measure_tracked(text, &self.font, size, weight, tracking)
    }

    /// A design icon by name, its top-left at (`x`, `y`), at its own size.
    pub fn icon(&mut self, id: &str, name: &str, x: f32, y: f32) {
        self.icon_with(id, name, x, y, &[]);
    }

    /// An icon with colours substituted in its markup (`currentColor`, or a state colour).
    pub fn icon_with(&mut self, id: &str, name: &str, x: f32, y: f32, recolor: &[(&str, &str)]) {
        let (w, h) = crate::hud::icons::size(name).unwrap_or((0.0, 0.0));
        let rect = [x, y, w, h];
        self.icons.push(IconDraw {
            name: name.to_string(),
            rect,
            alpha: self.alpha,
            recolor: recolor.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            fit: false,
            corners: None,
            markup: None,
        });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// An icon squeezed into `rect` the way a flex item shrinks an `<svg>` (aspect kept, centred).
    pub fn icon_in(&mut self, id: &str, name: &str, rect: [f32; 4], recolor: &[(&str, &str)]) {
        self.icons.push(IconDraw {
            name: name.to_string(),
            rect,
            alpha: self.alpha,
            recolor: recolor.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            fit: true,
            corners: None,
            markup: None,
        });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// Runtime SVG markup (a diagram built from data), rasterised at `rect`'s size.
    pub fn svg(&mut self, id: &str, markup: String, rect: [f32; 4]) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        markup.hash(&mut h);
        self.icons.push(IconDraw {
            name: format!("svg-{:016x}", h.finish()),
            rect,
            alpha: self.alpha,
            recolor: Vec::new(),
            fit: true,
            corners: None,
            markup: Some(markup),
        });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// An icon whose own `rect` lies in a CSS 3D plane, drawn into its projected corners.
    pub fn icon_projected(&mut self, id: &str, name: &str, rect: [f32; 4], corners: [[f32; 2]; 4]) {
        self.icons.push(IconDraw {
            name: name.to_string(),
            rect,
            alpha: self.alpha,
            recolor: Vec::new(),
            fit: true,
            corners: Some(corners),
            markup: None,
        });
        self.log.shape(id, "icon", bounds(&corners), None, 0.0);
    }

    /// A pixmap drawn into four projected corners.
    pub fn pixmap_projected(&mut self, id: &str, key: &str, corners: [[f32; 2]; 4]) {
        let rect = bounds(&corners);
        self.pixmaps.push(TrayQuad { key: key.to_string(), rect, alpha: self.alpha, corners: Some(corners) });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// Logs a shape that was drawn as part of something else (a rasterised diagram).
    pub fn note(&mut self, id: &str, kind: &'static str, rect: [f32; 4], color: Option<[f32; 4]>, radius: f32) {
        self.log.shape(id, kind, rect, color, radius);
    }

    /// Wrapped text at `size`/`weight` in a `width` column, each line a Chrome line box of
    /// `line_height`; one log entry with the lines' union. Returns the number of lines.
    #[allow(clippy::too_many_arguments)]
    pub fn paragraph(
        &mut self,
        id: &str,
        text: &str,
        x: f32,
        top: f32,
        width: f32,
        size: f32,
        weight: u16,
        line_height: f32,
        color: [f32; 4],
        align: Align,
    ) -> usize {
        self.flow(id, &[Run::text(text, weight, color)], x, top, width, size, line_height, align)
    }

    /// Inline runs (mixed weights and colours, tags, underlined links) flowed and wrapped in a
    /// `width` column. Each run logs the union of its pieces under its id. Returns the lines.
    #[allow(clippy::too_many_arguments)]
    pub fn flow(&mut self, id: &str, runs: &[Run], x: f32, top: f32, width: f32, size: f32, line_height: f32, align: Align) -> usize {
        let fragments = layout_flow(runs, &self.font, size, width);
        let lines = fragments.last().map_or(0, |f| f.line + 1);
        let mut line_width = vec![0.0f32; lines];
        for f in &fragments {
            line_width[f.line] = line_width[f.line].max(f.x + f.width);
        }
        let mut unions: Vec<Option<[f32; 4]>> = vec![None; runs.len()];
        for f in &fragments {
            let run = &runs[f.run];
            let shift = match align {
                Align::Left => 0.0,
                Align::Center => (width - line_width[f.line]) * 0.5,
                Align::Right => width - line_width[f.line],
            };
            let line_top = top + f.line as f32 * line_height;
            let (box_h, base) = crate::hud::text::css_box(&self.font, size, run.weight);
            let box_top = line_top + crate::hud::text::line_box_offset(&self.font, size, run.weight, line_height);
            let mut tx = x + f.x + shift;
            if let Some(tag) = run.tag {
                let plate_top = line_top + ((line_height - tag.height) * 0.5).floor();
                let plate = [tx, plate_top, f.width, tag.height];
                let tag_id = run.id.clone().unwrap_or_else(|| id.to_string());
                self.plate(&tag_id, plate, tag.radius, tag.fill);
                tx += tag.pad;
            }
            let text_w = if run.tag.is_some() { f.width - run.tag.map_or(0.0, |t| t.pad * 2.0) } else { f.width };
            let (ascent, _) = crate::hud::text::metrics(&self.font, size, run.weight);
            self.runs.push(TextRun {
                text: f.text.trim_end_matches(' ').to_string(),
                x: tx,
                y: box_top + base - ascent,
                size,
                weight: run.weight,
                color: self.ink(run.color),
                tracking: 0.0,
            });
            if run.underline {
                let (offset, thickness) = crate::hud::text::underline(&self.font, size, run.weight);
                let y = box_top + base + offset;
                self.panels.push(PanelInstance::fill([tx, y, text_w, thickness], 0.0, with_alpha(run.color, self.alpha)));
            }
            let r = [tx, box_top, text_w, box_h];
            unions[f.run] = Some(match unions[f.run] {
                None => r,
                Some(u) => {
                    let (x0, y0) = (u[0].min(r[0]), u[1].min(r[1]));
                    let (x1, y1) = ((u[0] + u[2]).max(r[0] + r[2]), (u[1] + u[3]).max(r[1] + r[3]));
                    [x0, y0, x1 - x0, y1 - y0]
                }
            });
        }
        for (run, rect) in runs.iter().zip(unions) {
            if let Some(rect) = rect {
                let text = run.text.trim();
                let rid = run.id.clone().unwrap_or_else(|| id.to_string());
                self.log.text(rid, text, rect, run.color, size, run.weight, 0.0);
            }
        }
        lines
    }

    /// An application-supplied pixmap (tray icons), already uploaded under `key`.
    pub fn pixmap(&mut self, id: &str, key: &str, rect: [f32; 4]) {
        self.pixmaps.push(TrayQuad { key: key.to_string(), rect, alpha: self.alpha, corners: None });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

}

impl SpatilState {
    /// Hands a canvas to this frame's HUD base layer, uploading icons new to this scale.
    pub fn commit_canvas(&mut self, canvas: Canvas) {
        commit(&mut self.wgpu_state, &mut self.hud_log, canvas);
    }
}

/// A canvas into a renderer's HUD base layer (the compositor's, or a client's), its icons
/// uploaded at the HUD scale, its layout record appended to `log`.
pub fn commit(wgpu: &mut crate::renderer::WgpuState, log: &mut HudLog, canvas: Canvas) {
    {
        let scale = wgpu.hud_scale;
        let base = [
            wgpu.panels.len(),
            wgpu.tray_layout.len(),
            wgpu.text_runs.len(),
        ];
        let lens = [canvas.panels.len(), canvas.icons.len(), canvas.runs.len()];
        // Pixmaps follow the canvas's icons in the quad list, so they join its last segment.
        let quads = lens[1] + canvas.pixmaps.len();
        for (i, (clip, start)) in canvas.segments.iter().enumerate() {
            let end = canvas.segments.get(i + 1).map_or([lens[0], quads, lens[2]], |(_, m)| *m);
            wgpu.hud_segments.push(crate::renderer::HudSegment {
                clip: *clip,
                start: [base[0] + start[0], base[1] + start[1], base[2] + start[2]],
                end: [base[0] + end[0], base[1] + end[1], base[2] + end[2]],
            });
        }
        // A textured quad carries one uniform, so each placement of an icon gets its own quad.
        let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for icon in canvas.icons {
            let variant = crate::hud::icons::variant_key(&icon.name, scale, &icon.recolor, icon.fit.then_some((icon.rect[2], icon.rect[3])));
            let n = seen.entry(variant.clone()).or_insert(0);
            let key = format!("{variant}#{n}");
            *n += 1;
            if !wgpu.has_tray_icon(&key) {
                let pixmap = match &icon.markup {
                    Some(svg) => crate::hud::icons::rasterize_fit(svg, icon.rect[2], icon.rect[3], scale),
                    None => crate::hud::icons::render(&icon.name, scale, &icon.recolor, icon.fit.then_some((icon.rect[2], icon.rect[3]))),
                };
                let Some(pixmap) = pixmap else {
                    tracing::warn!("no design icon called {:?}", icon.name);
                    continue;
                };
                wgpu.upload_tray_icon(key.clone(), pixmap.width, pixmap.height, &pixmap.bgra);
            }
            wgpu.tray_layout.push(TrayQuad { key, rect: icon.rect, alpha: icon.alpha, corners: icon.corners });
        }
        wgpu.tray_layout.extend(canvas.pixmaps);
        wgpu.panels.extend(canvas.panels);
        wgpu.text_runs.extend(canvas.runs);
        if log.enabled {
            log.entries.extend(canvas.log.entries);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::widgets::hex;

    fn fonts() -> bool {
        crate::hud::text::ensure_fonts();
        crate::hud::text::fonts_available()
    }

    #[test]
    fn a_plan_step_flows_like_chrome() {
        if !fonts() {
            return;
        }
        let tag = Tag { fill: hex("#2B3037"), pad: 7.0, height: 21.0, radius: 6.0 };
        let w = hex("#F2F4F8");
        let runs = [
            Run::text("Group ", 400, w),
            Run::text("kitty", 400, w).tag(tag),
            Run::text(" and ", 400, w),
            Run::text("Firefox", 400, w).tag(tag),
            Run::text(" into a new constellation, ", 400, w),
            Run::text("Research", 500, w),
        ];
        let f = layout_flow(&runs, "Noto Sans", 12.5, 288.0);
        // AgentPlan.spec.json #18-21, relative to the step's text column at x=62.
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        assert!(near(f[0].width, 40.25), "Group: {}", f[0].width);
        assert!(near(f[1].x, 40.25) && near(f[1].width, 39.31), "kitty tag: {:?}", f[1]);
        assert!(near(f[3].x, 108.5) && near(f[3].width, 53.91), "Firefox tag: {:?}", f[3]);
        let research = f.iter().find(|p| p.run == 5).unwrap();
        assert_eq!(research.line, 1, "Research wraps to the second line");
        assert!(near(research.x, 81.94), "Research at {}", research.x);
        assert!(f.iter().filter(|p| p.line == 1).all(|p| p.run >= 4));
    }

    #[test]
    fn paragraphs_wrap_at_the_spec_width() {
        if !fonts() {
            return;
        }
        let text = "Restart to finish installing 14 updates. Your windows will be where you left them.";
        let f = layout_flow(&[Run::text(text, 400, [1.0; 4])], "Noto Sans", 12.0, 282.0);
        assert_eq!(f.len(), 2, "Alerts.spec.json #19 is two lines");
        assert!(f[1].text.starts_with("windows"), "{:?}", f[1].text);
        assert!((f[0].width.max(f[1].width) - 241.48).abs() < 1.0);
        // A space never starts a line.
        assert!(f.iter().all(|p| !p.text.starts_with(' ')));
    }
}
