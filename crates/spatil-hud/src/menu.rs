use crate::render::panel::{PanelInstance, PanelKind};
use crate::render::text::TextRun;
use crate::motion::{UNSEEN, spring_to};
use crate::tone::{Edge, Look, Tone};
use crate::widgets::with_alpha;

const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 5.0;
const GUTTER: f32 = 18.0;
const SEPARATOR_H: f32 = 7.0;
const RADIUS: f32 = 8.0;
const MIN_WIDTH: f32 = 150.0;
const MAX_WIDTH: f32 = 360.0;
const GAP: f32 = 8.0;

const CHECK: &str = "✓";
const RADIO: &str = "•";
const ARROW: &str = "›";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    Checkmark(bool),
    Radio(bool),
}

#[derive(Debug, Clone)]
pub struct MenuNode {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    pub toggle: Option<Toggle>,
    pub submenu: bool,
    pub children: Vec<MenuNode>,
}

impl Default for MenuNode {
    fn default() -> Self {
        Self {
            id: 0,
            label: String::new(),
            enabled: true,
            separator: false,
            toggle: None,
            submenu: false,
            children: Vec::new(),
        }
    }
}

impl MenuNode {
    pub fn selectable(&self) -> bool {
        !self.separator && self.enabled
    }
}

pub struct OpenMenu {
    pub key: String,
    pub bus: String,
    pub path: String,
    pub root: MenuNode,
    pub trail: Vec<usize>,
    pub highlighted: Option<usize>,
    /// The keys chose that row, so it has their ring.
    pub by_keys: bool,
    pub anchor: [f32; 4],
}

#[derive(Default)]
pub struct MenuRuntime {
    pub open: Option<OpenMenu>,
    pub rect: [f32; 4],
    rows: Vec<(usize, [f32; 4])>,
    pub alpha: f32,
    velocity: f32,
}

impl MenuRuntime {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens `root` beside `anchor` under `key`; a `shell:` bus routes choices back in.
    pub fn open_root(&mut self, key: String, bus: String, root: MenuNode, anchor: [f32; 4]) {
        self.open = Some(OpenMenu { key, bus, path: String::new(), root, trail: Vec::new(), highlighted: None, by_keys: false, anchor });
    }

    pub fn close(&mut self) {
        self.rows.clear();
        self.open = None;
    }

    pub fn open_menu(&self) -> Option<&OpenMenu> {
        self.open.as_ref()
    }

    pub fn highlight(&mut self, index: Option<usize>) {
        if let Some(open) = &mut self.open {
            open.highlighted = index;
        }
    }

    /// Eases the menu in or out and lays it out inside `zone`.
    /// True: it still moves.
    #[must_use]
    pub fn tick_in(&mut self, dt_ms: f32, font: &str, font_size: f32, zone: [f32; 4]) -> bool {
        let dt = dt_ms / 1000.0;
        let target = if self.open.is_some() { 1.0 } else { 0.0 };
        let (alpha, velocity, moves) = spring_to(self.alpha, self.velocity, target, 240.0, 27.0, dt, UNSEEN);
        self.alpha = alpha.clamp(0.0, 1.0);
        self.velocity = velocity;
        let Some(open) = &self.open else {
            return moves;
        };
        let (width, height, rows) = layout(open.level(), font, font_size);
        let rect = place(open.anchor, width, height, zone);
        self.rect = rect;
        self.rows = rows.into_iter().map(|(index, r)| (index, [rect[0] + r[0], rect[1] + r[1], r[2], r[3]])).collect();
        moves
    }

    pub fn row_at(&self, point: impl Into<(f64, f64)>) -> Option<usize> {
        if !self.visible() {
            return None;
        }
        let (x, y) = point.into();
        self.rows.iter().find_map(|(index, rect)| {
            let inside = x >= rect[0] as f64
                && x <= (rect[0] + rect[2]) as f64
                && y >= rect[1] as f64
                && y <= (rect[1] + rect[3]) as f64;
            inside.then_some(*index)
        })
    }

    /// The menu on its enamel surface: rows, ticks, highlight.
    pub fn draw(&self, font: &str, font_size: f32, panels: &mut Vec<PanelInstance>, runs: &mut Vec<TextRun>) {
        if !self.visible() {
            return;
        }
        let Some(open) = &self.open else {
            return;
        };
        let items = open.level();
        let alpha = self.alpha;

        panels.push(PanelInstance::new(self.rect, RADIUS, alpha, PanelKind::Surface));
        panels.extend(Edge::Plain.round(self.rect, RADIUS, alpha));

        let mut text = Tone::Text.rgba();
        let mut dim = Tone::MenuOff.rgba();

        for (index, rect) in &self.rows {
            let Some(node) = items.get(*index) else {
                continue;
            };
            if node.separator {
                let line = [rect[0] + PAD_X, rect[1] + rect[3] * 0.5, rect[2] - PAD_X * 2.0, 1.0];
                panels.push(PanelInstance::new(line, 0.0, alpha, PanelKind::Rule));
                continue;
            }
            if open.highlighted == Some(*index) && node.enabled {
                panels.push(PanelInstance::new(*rect, RADIUS * 0.5, alpha, PanelKind::Highlight));
                if open.by_keys {
                    let ring = with_alpha(Tone::AccentLine.rgba(), alpha);
                    panels.push(PanelInstance::outline(*rect, RADIUS * 0.5, crate::widgets::ring_size().1, ring));
                } else {
                    panels.extend(Edge::Chosen.round(*rect, RADIUS * 0.5, alpha));
                }
            }

            let color = if node.enabled {
                text[3] = alpha;
                text
            } else {
                dim[3] = if Look::worn().more { alpha } else { alpha * 0.8 };
                dim
            };
            let baseline_y = rect[1] + PAD_Y;

            if let Some(toggle) = node.toggle {
                let (mark, on) = match toggle {
                    Toggle::Checkmark(on) => (CHECK, on),
                    Toggle::Radio(on) => (RADIO, on),
                };
                if on {
                    runs.push(TextRun {
                        text: mark.to_string(),
                        x: rect[0] + PAD_X,
                        y: baseline_y,
                        size: font_size,
                        weight: crate::text::REGULAR,
                        color,
                        tracking: 0.0,
                    });
                }
            }

            runs.push(TextRun {
                text: node.label.clone(),
                x: rect[0] + PAD_X + GUTTER,
                y: baseline_y,
                size: font_size,
                weight: crate::text::REGULAR,
                color,
                tracking: 0.0,
            });

            if node.submenu {
                let arrow_w = crate::text::measure(ARROW, font, font_size, crate::text::REGULAR);
                runs.push(TextRun {
                    text: ARROW.to_string(),
                    x: rect[0] + rect[2] - PAD_X - arrow_w,
                    y: baseline_y,
                    size: font_size,
                    weight: crate::text::REGULAR,
                    color,
                    tracking: 0.0,
                });
            }
        }
    }


    pub fn visible(&self) -> bool {
        self.open.is_some() && self.alpha > 0.01
    }
}

impl OpenMenu {
    /// The submenu currently drilled into, or the root.
    pub fn level(&self) -> &[MenuNode] {
        let mut current = &self.root.children;
        for index in &self.trail {
            let Some(node) = current.get(*index) else {
                break;
            };
            current = &node.children;
        }
        current
    }

    pub fn title(&self) -> Option<&str> {
        let mut node = &self.root;
        for index in &self.trail {
            node = node.children.get(*index)?;
        }
        (!self.trail.is_empty()).then_some(node.label.as_str())
    }
}

fn row_height(font_size: f32) -> f32 {
    crate::text::line_height(font_size).ceil() + PAD_Y * 2.0
}

/// Measures the panel and each row's box, in panel-local coordinates.
fn layout(
    items: &[MenuNode],
    font: &str,
    font_size: f32,
) -> (f32, f32, Vec<(usize, [f32; 4])>) {
    let row_h = row_height(font_size);
    let mut width: f32 = MIN_WIDTH;
    for node in items {
        if node.separator {
            continue;
        }
        let text_w = crate::text::measure(&node.label, font, font_size, crate::text::REGULAR);
        width = width.max(text_w + GUTTER + PAD_X * 2.0 + GUTTER);
    }
    width = width.min(MAX_WIDTH);

    let mut rows = Vec::new();
    let mut y = PAD_Y;
    for (index, node) in items.iter().enumerate() {
        let h = if node.separator { SEPARATOR_H } else { row_h };
        rows.push((index, [0.0, y, width, h]));
        y += h;
    }
    (width, y + PAD_Y, rows)
}

/// Places the panel beside `anchor`, flipping and clamping to stay in `zone`.
fn place(
    anchor: [f32; 4],
    width: f32,
    height: f32,
    zone: [f32; 4],
) -> [f32; 4] {
    let [zx, zy, zw, zh] = zone;

    let right_room = (zx + zw) - (anchor[0] + anchor[2]);
    let left_room = anchor[0] - zx;
    let x = if right_room >= width + GAP || right_room >= left_room {
        anchor[0] + anchor[2] + GAP
    } else {
        anchor[0] - GAP - width
    };

    let below_room = (zy + zh) - anchor[1];
    let y = if below_room >= height {
        anchor[1]
    } else {
        anchor[1] + anchor[3] - height
    };

    [
        x.clamp(zx, (zx + zw - width).max(zx)),
        y.clamp(zy, (zy + zh - height).max(zy)),
        width,
        height,
    ]
}

#[cfg(test)]
#[path = "tests/menu.rs"]
mod tests;
