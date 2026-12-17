use smithay::utils::{Logical, Point};

use crate::hud::menu::{MenuNode, OpenMenu, Toggle};
use crate::hud::render::panel::PanelInstance;
use crate::hud::render::text::TextRun;
use crate::state::SpatilState;

impl SpatilState {
    pub fn menu_is_open(&self) -> bool {
        self.menu.is_open()
    }

    pub fn open_menu(&mut self, key: String, bus: String, path: String, root: MenuNode, anchor: [f32; 4]) {
        if root.children.is_empty() {
            tracing::debug!(key, "tray menu is empty; not opening");
            return;
        }
        self.menu.open = Some(OpenMenu {
            key,
            bus,
            path,
            root,
            trail: Vec::new(),
            highlighted: None,
            anchor,
        });
    }

    /// A dropdown's options in the HUD menu, the chosen one ticked; routed back by `name`.
    pub fn open_choice(&mut self, name: &str, options: &[&str], selected: usize, anchor: [f32; 4]) {
        let children = options
            .iter()
            .enumerate()
            .map(|(i, label)| MenuNode {
                id: i as i32,
                label: label.to_string(),
                toggle: Some(Toggle::Radio(i == selected)),
                ..MenuNode::default()
            })
            .collect();
        let root = MenuNode { children, submenu: true, ..MenuNode::default() };
        self.open_menu(name.to_string(), format!("familiar:{name}"), String::new(), root, anchor);
    }

    pub fn close_menu(&mut self) -> bool {
        let was_open = self.menu.is_open();
        self.menu.close();
        was_open
    }

    pub fn tick_menu(&mut self, dt_ms: f32) {
        let (font, size, zone) = (self.config.shell.font.clone(), self.config.shell.font_size, self.orb_zone());
        let zone = [zone.loc.x, zone.loc.y, zone.size.w, zone.size.h].map(|v| v as f32);
        self.menu.tick_in(dt_ms, &font, size, zone);
    }

    pub fn menu_at(&self, point: Point<f64, Logical>) -> Option<usize> {
        self.menu.row_at(point)
    }

    pub fn menu_contains(&self, point: Point<f64, Logical>) -> bool {
        if !self.menu.visible() {
            return false;
        }
        let r = self.menu.rect;
        point.x >= r[0] as f64
            && point.x <= (r[0] + r[2]) as f64
            && point.y >= r[1] as f64
            && point.y <= (r[1] + r[3]) as f64
    }

    pub fn menu_hover(&mut self, point: Point<f64, Logical>) {
        let index = self.menu_at(point);
        if let Some(open) = &mut self.menu.open {
            open.highlighted = index;
        }
    }

    /// Activates the highlighted row: descends into a submenu, or fires the item.
    pub fn menu_activate(&mut self, index: usize) {
        let Some(open) = &self.menu.open else {
            return;
        };
        let Some(node) = open.level().get(index) else {
            return;
        };
        if !node.selectable() {
            return;
        }
        if node.submenu && !node.children.is_empty() {
            if let Some(open) = &mut self.menu.open {
                open.trail.push(index);
                open.highlighted = None;
            }
            return;
        }

        let (bus, path, id) = (open.bus.clone(), open.path.clone(), node.id);
        if let Some(name) = bus.strip_prefix("familiar:") {
            let name = name.to_string();
            self.close_menu();
            self.choice_made(&name, id.max(0) as usize);
            return;
        }
        self.close_menu();
        self.close_orb();
        self.send_menu_event(bus, path, id);
    }

    pub fn menu_back(&mut self) -> bool {
        let Some(open) = &mut self.menu.open else {
            return false;
        };
        if open.trail.pop().is_some() {
            open.highlighted = None;
            return true;
        }
        false
    }

    /// Moves the highlight by `delta`, skipping separators and disabled rows.
    pub fn menu_step(&mut self, delta: isize) {
        let Some(open) = &self.menu.open else {
            return;
        };
        let items = open.level();
        let selectable: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, node)| node.selectable())
            .map(|(index, _)| index)
            .collect();
        if selectable.is_empty() {
            return;
        }
        let position = open
            .highlighted
            .and_then(|current| selectable.iter().position(|index| *index == current));
        let next = match position {
            Some(pos) => {
                let len = selectable.len() as isize;
                selectable[(((pos as isize + delta) % len + len) % len) as usize]
            }
            None if delta >= 0 => selectable[0],
            None => selectable[selectable.len() - 1],
        };
        if let Some(open) = &mut self.menu.open {
            open.highlighted = Some(next);
        }
    }

    /// Jumps the highlight to the first selectable row, or the last when `end`.
    pub fn menu_home(&mut self, end: bool) {
        if let Some(open) = &mut self.menu.open {
            open.highlighted = None;
        }
        self.menu_step(if end { -1 } else { 1 });
    }

    pub fn menu_highlighted(&self) -> Option<usize> {
        self.menu.open.as_ref().and_then(|open| open.highlighted)
    }

    pub fn menu_draw(&self, panels: &mut Vec<PanelInstance>, runs: &mut Vec<TextRun>) {
        self.menu.draw(&self.config.shell.font, self.config.shell.font_size, panels, runs);
    }

    pub fn menu_report(&self) -> serde_json::Value {
        let Some(open) = &self.menu.open else {
            return serde_json::json!({ "open": false });
        };
        serde_json::json!({
            "open": true,
            "key": open.key,
            "path": open.path,
            "depth": open.trail.len(),
            "title": open.title(),
            "highlighted": open.highlighted,
            "alpha": self.menu.alpha,
            "rect": self.menu.rect,
            "rows": open.level().iter().map(|node| serde_json::json!({
                "id": node.id,
                "label": node.label,
                "enabled": node.enabled,
                "separator": node.separator,
                "submenu": node.submenu,
                "checked": match node.toggle {
                    Some(Toggle::Checkmark(on)) | Some(Toggle::Radio(on)) => Some(on),
                    None => None,
                },
            })).collect::<Vec<_>>(),
        })
    }
}
