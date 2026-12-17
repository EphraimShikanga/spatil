use crate::hud::render::panel::{PanelInstance, PanelKind};
use crate::hud::render::text::TextRun;
use crate::hud::motion::spring_step;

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

    /// Opens `root` beside `anchor` under `key`; a `familiar:` bus routes choices back in.
    pub fn open_root(&mut self, key: String, bus: String, root: MenuNode, anchor: [f32; 4]) {
        self.open = Some(OpenMenu { key, bus, path: String::new(), root, trail: Vec::new(), highlighted: None, anchor });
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
    pub fn tick_in(&mut self, dt_ms: f32, font: &str, font_size: f32, zone: [f32; 4]) {
        let dt = dt_ms / 1000.0;
        let target = if self.open.is_some() { 1.0 } else { 0.0 };
        let (alpha, velocity) = spring_step(self.alpha, self.velocity, target, 240.0, 27.0, dt);
        self.alpha = alpha.clamp(0.0, 1.0);
        self.velocity = velocity;
        let Some(open) = &self.open else {
            return;
        };
        let (width, height, rows) = layout(open.level(), font, font_size);
        let rect = place(open.anchor, width, height, zone);
        self.rect = rect;
        self.rows = rows.into_iter().map(|(index, r)| (index, [rect[0] + r[0], rect[1] + r[1], r[2], r[3]])).collect();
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

        let mut text = spatil_config::parse_hex_color("#F2F4F8");
        let mut dim = spatil_config::parse_hex_color("#8A909B");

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
            }

            let color = if node.enabled {
                text[3] = alpha;
                text
            } else {
                dim[3] = alpha * 0.8;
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
                        weight: crate::hud::text::REGULAR,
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
                weight: crate::hud::text::REGULAR,
                color,
                tracking: 0.0,
            });

            if node.submenu {
                let arrow_w = crate::hud::text::measure(ARROW, font, font_size, crate::hud::text::REGULAR);
                runs.push(TextRun {
                    text: ARROW.to_string(),
                    x: rect[0] + rect[2] - PAD_X - arrow_w,
                    y: baseline_y,
                    size: font_size,
                    weight: crate::hud::text::REGULAR,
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
    crate::hud::text::line_height(font_size).ceil() + PAD_Y * 2.0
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
        let text_w = crate::hud::text::measure(&node.label, font, font_size, crate::hud::text::REGULAR);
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
mod tests {
    use super::*;

    fn zone(w: i32, h: i32) -> [f32; 4] {
        [0.0, 0.0, w as f32, h as f32]
    }

    fn item(id: i32, label: &str) -> MenuNode {
        MenuNode {
            id,
            label: label.to_string(),
            ..Default::default()
        }
    }

    fn separator() -> MenuNode {
        MenuNode {
            separator: true,
            ..Default::default()
        }
    }

    fn menu(items: Vec<MenuNode>) -> OpenMenu {
        OpenMenu {
            key: "k".into(),
            bus: ":1.1".into(),
            path: "/MenuBar".into(),
            root: MenuNode {
                children: items,
                ..Default::default()
            },
            trail: Vec::new(),
            highlighted: None,
            anchor: [0.0; 4],
        }
    }

    #[test]
    fn separators_and_disabled_rows_are_not_selectable() {
        assert!(item(1, "One").selectable());
        assert!(!separator().selectable());
        assert!(!MenuNode { enabled: false, ..item(1, "One") }.selectable());
    }

    #[test]
    fn the_root_level_is_the_roots_children() {
        let open = menu(vec![item(1, "One"), item(2, "Two")]);
        assert_eq!(open.level().len(), 2);
        assert!(open.title().is_none(), "the root has no breadcrumb");
    }

    #[test]
    fn drilling_into_a_submenu_changes_the_level_and_the_title() {
        let mut child = item(10, "Networks");
        child.children = vec![item(11, "Home"), item(12, "Cafe")];
        child.submenu = true;
        let mut open = menu(vec![item(1, "One"), child]);

        open.trail.push(1);
        assert_eq!(open.level().len(), 2);
        assert_eq!(open.title(), Some("Networks"));
        assert_eq!(open.level()[0].label, "Home");
    }

    #[test]
    fn a_trail_pointing_at_nothing_does_not_panic() {
        let mut open = menu(vec![item(1, "One")]);
        open.trail.push(99);
        let _ = open.level();
        assert!(open.title().is_none());
    }

    #[test]
    fn every_row_gets_a_box_and_separators_are_shorter() {
        let items = vec![item(1, "One"), separator(), item(2, "Two")];
        let (width, height, rows) = layout(&items, "sans-serif", 12.0);
        assert_eq!(rows.len(), 3);
        assert!(width >= MIN_WIDTH && width <= MAX_WIDTH);
        assert!(rows[1].1[3] < rows[0].1[3], "the separator row is thinner");
        let total: f32 = rows.iter().map(|(_, r)| r[3]).sum();
        assert!(height >= total, "the panel encloses every row");
    }

    #[test]
    fn rows_stack_downwards_without_overlapping() {
        let items = vec![item(1, "One"), item(2, "Two"), item(3, "Three")];
        let (_, _, rows) = layout(&items, "sans-serif", 12.0);
        for pair in rows.windows(2) {
            let (a, b) = (pair[0].1, pair[1].1);
            assert!((a[1] + a[3] - b[1]).abs() < 0.01, "{a:?} then {b:?}");
        }
    }

    #[test]
    fn a_menu_opens_to_the_right_when_there_is_room() {
        let placed = place([100.0, 100.0, 26.0, 26.0], 180.0, 120.0, zone(1920, 1080));
        assert!(placed[0] >= 126.0);
    }

    #[test]
    fn a_menu_flips_left_and_up_rather_than_leave_the_zone() {
        let placed = place([1880.0, 1040.0, 26.0, 26.0], 200.0, 300.0, zone(1920, 1080));
        assert!(placed[0] + placed[2] <= 1920.0);
        assert!(placed[1] + placed[3] <= 1080.0);
        assert!(placed[0] >= 0.0 && placed[1] >= 0.0);
    }

    #[test]
    fn a_menu_taller_than_the_zone_is_still_pinned_inside_it() {
        let placed = place([10.0, 10.0, 26.0, 26.0], 200.0, 5000.0, zone(800, 600));
        assert!(placed[0] >= 0.0 && placed[1] >= 0.0);
    }
}
