//! One frame of HUD drawing in logical pixels: plates, text boxes, icons, and their layout record.

use crate::render::quad::TrayQuad;
use crate::render::panel::PanelInstance;
use crate::render::{HudRenderer, HudSegment};
use crate::render::text::TextRun;
use crate::hudlog::HudLog;
use crate::icons::{NONE, Swap};
use crate::tone::{Edge, Look, Paint, Tone};
use crate::widgets::{overlap, with_alpha};

/// One design icon placed this frame.
#[derive(Debug, Clone, PartialEq)]
pub struct IconDraw {
    pub name: String,
    pub rect: [f32; 4],
    pub alpha: f32,
    /// What its markup has changed, for state colours.
    pub recolor: Vec<Swap>,
    /// Drawn at `rect`'s size (`preserveAspectRatio` meet) rather than its own.
    pub fit: bool,
    /// Screen corners (TL, TR, BR, BL) when the icon lies in a CSS 3D plane.
    pub corners: Option<[[f32; 2]; 4]>,
    /// Markup built at runtime (a diagram), in place of a named asset.
    pub markup: Option<String>,
    /// `name` is the key of a texture already uploaded.
    pub uploaded: bool,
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
            let w = crate::text::measure(&run.text, font, size, run.weight) + tag.pad * 2.0;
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
                full: crate::text::measure(&t, font, size, run.weight),
                trimmed: crate::text::measure(trimmed_text, font, size, run.weight),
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
            crate::text::measure(&run.text, font, size, run.weight) + tag.pad * 2.0
        } else if at_end {
            crate::text::measure(out[i].text.trim_end_matches(' '), font, size, run.weight)
        } else {
            crate::text::measure(&out[i].text, font, size, run.weight)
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
    /// What everything is cut to, other clips too, and how long the record was when that began.
    sight: Option<([f32; 4], usize)>,
    /// Where the next letter goes, if something is typed into here.
    pub caret: Option<[f32; 4]>,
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
            log: HudLog::new(logging),
            segments: Vec::new(),
            sight: None,
            caret: None,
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
    /// Pixmaps are only cut by the last of them: they are drawn after everything else.
    pub fn begin_clip(&mut self, rect: [f32; 4]) {
        let rect = match self.sight {
            Some((sight, _)) => overlap(rect, sight).unwrap_or([sight[0], sight[1], 0.0, 0.0]),
            None => rect,
        };
        self.mark(Some(rect));
    }

    pub fn end_clip(&mut self) {
        self.mark(self.sight.map(|(sight, _)| sight));
    }

    /// Cuts everything from here on to `sight`, also what has a clip of its own.
    pub fn cut(&mut self, sight: Option<[f32; 4]>) {
        if let Some((sight, from)) = self.sight.take() {
            self.log.keep_in(from, sight);
        }
        self.sight = sight.map(|sight| (sight, self.log.len()));
        self.mark(sight);
    }

    fn sees(&self, rect: [f32; 4]) -> bool {
        self.sight.is_none_or(|(sight, _)| overlap(rect, sight).is_some())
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
                let mut m = crate::widgets::mix(backdrop, color, opacity * color[3]);
                m[3] = 1.0;
                m
            }
            None => color,
        };
        with_alpha(c, self.alpha)
    }

    /// The line before the next letter.
    pub fn caret(&mut self, id: &str, rect: [f32; 4]) {
        self.plate(id, rect, 0.0, Tone::Text);
        self.caret = Some(rect);
    }

    pub fn plate(&mut self, id: &str, rect: [f32; 4], radius: f32, color: impl Into<Paint>) {
        let Paint { rgba, tone } = color.into();
        self.panels.push(PanelInstance::fill(rect, radius, self.ink(rgba)));
        self.log.shape(id, "plate", rect, Some(rgba), radius);
        if let Some(edge) = tone.and_then(Tone::edge) {
            self.edge(rect, radius, edge);
        }
    }

    /// A plate over what is drawn in `rect` already, and under its words and icons: cut off where they are.
    pub fn under_words(&mut self, id: &str, rect: [f32; 4], radius: f32, color: [f32; 4]) {
        let within = |x: f32, y: f32| x >= rect[0] && x < rect[0] + rect[2] && y >= rect[1] && y < rect[1] + rect[3];
        let middle = |r: &[f32; 4]| within(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        let words = |from: [usize; 3], to: [usize; 3]| {
            self.icons[from[1]..to[1]].iter().any(|icon| middle(&icon.rect)) || self.runs[from[2]..to[2]].iter().any(|run| within(run.x, run.y))
        };
        let plates = |from: [usize; 3], to: [usize; 3]| self.panels[from[0]..to[0]].iter().any(|panel| panel.rect == rect);
        let end = |i: usize| self.segments.get(i + 1).map_or(self.marks(), |(_, start)| *start);
        let of = |has: &dyn Fn([usize; 3], [usize; 3]) -> bool| (0..self.segments.len()).rev().find(|i| has(self.segments[*i].1, end(*i)));
        let segment = of(&words).or_else(|| of(&plates));
        let at = segment.map_or(self.panels.len(), |i| end(i)[0]);
        self.panels.insert(at, PanelInstance::fill(rect, radius, self.ink(color)));
        for (_, start) in self.segments.iter_mut().skip(segment.map_or(usize::MAX, |i| i + 1)) {
            start[0] += 1;
        }
        self.log.shape(id, "plate", rect, Some(color), radius);
    }

    /// The outline of what can be pressed or is chosen. Nothing at normal contrast.
    pub fn edge(&mut self, rect: [f32; 4], radius: f32, edge: Edge) {
        if Look::worn().more {
            let radius = radius.min(rect[2].min(rect[3]) * 0.5);
            self.panels.push(PanelInstance::outline(rect, radius, edge.width(), self.ink(edge.tone().rgba())));
        }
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
        self.log.forget(id);
        self.log.shape(id, "plate", rect, None, 0.0);
    }

    /// What a painter without a canvas has made, such as a menu.
    #[cfg(feature = "design-fixture")]
    pub(crate) fn ready_made(&mut self, panels: Vec<PanelInstance>, runs: Vec<TextRun>) {
        self.panels.extend(panels);
        self.runs.extend(runs);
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
        let (h, base) = crate::text::css_box(&self.font, size, weight);
        let (ascent, _) = crate::text::metrics(&self.font, size, weight);
        let w = crate::text::measure_tracked(text, &self.font, size, weight, tracking);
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
        crate::text::measure_tracked(text, &self.font, size, weight, tracking)
    }

    /// A design icon by name, its top-left at (`x`, `y`), at its own size.
    fn add_icon(&mut self, icon: IconDraw) {
        if self.sees(icon.corners.as_ref().map_or(icon.rect, bounds)) {
            self.icons.push(icon);
        }
    }

    pub fn icon(&mut self, id: &str, name: &str, x: f32, y: f32) {
        self.icon_with(id, name, x, y, &NONE);
    }

    /// An icon with colours substituted in its markup (`currentColor`, or a state colour).
    pub fn icon_with(&mut self, id: &str, name: &str, x: f32, y: f32, recolor: &[impl Into<Swap> + Copy]) {
        let (w, h) = crate::icons::size(name).unwrap_or((0.0, 0.0));
        let rect = [x, y, w, h];
        self.add_icon(IconDraw {
            name: name.to_string(),
            rect,
            alpha: self.alpha,
            recolor: recolor.iter().map(|&swap| swap.into()).collect(),
            fit: false,
            corners: None,
            markup: None,
            uploaded: false,
        });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// An icon squeezed into `rect` the way a flex item shrinks an `<svg>` (aspect kept, centred).
    pub fn icon_in(&mut self, id: &str, name: &str, rect: [f32; 4], recolor: &[impl Into<Swap> + Copy]) {
        self.add_icon(IconDraw {
            name: name.to_string(),
            rect,
            alpha: self.alpha,
            recolor: recolor.iter().map(|&swap| swap.into()).collect(),
            fit: true,
            corners: None,
            markup: None,
            uploaded: false,
        });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// Runtime SVG markup (a diagram built from data), rasterised at `rect`'s size.
    pub fn svg(&mut self, id: &str, markup: String, rect: [f32; 4]) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        markup.hash(&mut h);
        self.add_icon(IconDraw {
            name: format!("svg-{:016x}", h.finish()),
            rect,
            alpha: self.alpha,
            recolor: Vec::new(),
            fit: true,
            corners: None,
            markup: Some(markup),
            uploaded: false,
        });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// A texture already uploaded under `key`, in order with the icons and clipped like them.
    pub fn picture(&mut self, id: &str, key: &str, rect: [f32; 4]) {
        self.add_icon(IconDraw {
            name: key.to_string(),
            rect,
            alpha: self.alpha,
            recolor: Vec::new(),
            fit: true,
            corners: None,
            markup: None,
            uploaded: true,
        });
        self.log.shape(id, "icon", rect, None, 0.0);
    }

    /// An icon whose own `rect` lies in a CSS 3D plane, drawn into its projected corners.
    pub fn icon_projected(&mut self, id: &str, name: &str, rect: [f32; 4], corners: [[f32; 2]; 4]) {
        self.add_icon(IconDraw {
            name: name.to_string(),
            rect,
            alpha: self.alpha,
            recolor: Vec::new(),
            fit: true,
            corners: Some(corners),
            markup: None,
            uploaded: false,
        });
        self.log.shape(id, "icon", bounds(&corners), None, 0.0);
    }

    /// A pixmap drawn into four projected corners.
    pub fn pixmap_projected(&mut self, id: &str, key: &str, corners: [[f32; 2]; 4]) {
        let rect = bounds(&corners);
        if self.sees(rect) {
            self.pixmaps.push(TrayQuad { key: key.to_string(), rect, alpha: self.alpha, corners: Some(corners) });
        }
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
            let (box_h, base) = crate::text::css_box(&self.font, size, run.weight);
            let box_top = line_top + crate::text::line_box_offset(&self.font, size, run.weight, line_height);
            let mut tx = x + f.x + shift;
            if let Some(tag) = run.tag {
                let plate_top = line_top + ((line_height - tag.height) * 0.5).floor();
                let plate = [tx, plate_top, f.width, tag.height];
                let tag_id = run.id.clone().unwrap_or_else(|| id.to_string());
                self.plate(&tag_id, plate, tag.radius, tag.fill);
                tx += tag.pad;
            }
            let text_w = if run.tag.is_some() { f.width - run.tag.map_or(0.0, |t| t.pad * 2.0) } else { f.width };
            let (ascent, _) = crate::text::metrics(&self.font, size, run.weight);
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
                let (offset, thickness) = crate::text::underline(&self.font, size, run.weight);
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
        if self.sees(rect) {
            self.pixmaps.push(TrayQuad { key: key.to_string(), rect, alpha: self.alpha, corners: None });
        }
        self.log.shape(id, "icon", rect, None, 0.0);
    }

}

/// A canvas into a renderer's HUD base layer (the compositor's, or a client's), its icons
/// uploaded at the HUD scale, its layout record appended to `log`.
pub fn commit(hud: &mut HudRenderer, log: &mut HudLog, canvas: Canvas) {
    {
        let scale = hud.scale;
        let base = [
            hud.panels.len(),
            hud.tray_layout.len(),
            hud.text_runs.len(),
        ];
        let lens = [canvas.panels.len(), canvas.icons.len(), canvas.runs.len()];
        // Pixmaps follow the canvas's icons in the quad list, so they join its last segment.
        let quads = lens[1] + canvas.pixmaps.len();
        for (i, (clip, start)) in canvas.segments.iter().enumerate() {
            let end = canvas.segments.get(i + 1).map_or([lens[0], quads, lens[2]], |(_, m)| *m);
            hud.segments.push(HudSegment {
                clip: *clip,
                start: [base[0] + start[0], base[1] + start[1], base[2] + start[2]],
                end: [base[0] + end[0], base[1] + end[1], base[2] + end[2]],
            });
        }
        // A textured quad carries one uniform, so each placement of an icon in the frame, in
        // whichever canvas, gets its own quad.
        for icon in canvas.icons {
            if icon.uploaded {
                let key = hud.icon_again(&icon.name);
                hud.tray_layout.push(TrayQuad { key, rect: icon.rect, alpha: icon.alpha, corners: None });
                continue;
            }
            let variant = crate::icons::variant_key(&icon.name, scale, &icon.recolor, icon.fit.then_some((icon.rect[2], icon.rect[3])));
            let key = format!("{variant}#{}", hud.placed(&variant, '#'));
            if !hud.has_tray_icon(&key) {
                let pixmap = match &icon.markup {
                    Some(svg) => crate::icons::rasterize_fit(svg, icon.rect[2], icon.rect[3], scale),
                    None => crate::icons::render(&icon.name, scale, &icon.recolor, icon.fit.then_some((icon.rect[2], icon.rect[3]))),
                };
                let Some(pixmap) = pixmap else {
                    tracing::warn!("no design icon called {:?}", icon.name);
                    continue;
                };
                hud.upload_tray_icon(key.clone(), pixmap.width, pixmap.height, &pixmap.bgra);
            }
            hud.tray_layout.push(TrayQuad { key, rect: icon.rect, alpha: icon.alpha, corners: icon.corners });
        }
        for pixmap in canvas.pixmaps {
            let key = hud.icon_again(&pixmap.key);
            hud.tray_layout.push(TrayQuad { key, ..pixmap });
        }
        hud.panels.extend(canvas.panels);
        hud.text_runs.extend(canvas.runs);
        log.append(canvas.log);
    }
}


#[cfg(test)]
#[path = "tests/canvas.rs"]
mod tests;
