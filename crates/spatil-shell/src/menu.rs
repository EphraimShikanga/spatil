//! The HUD menu: tray menus, and the dropdowns of the card.

use crate::geom::Point;
use spatil_hud::menu::{MenuNode, OpenMenu, Toggle};
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::render::text::TextRun;

use crate::{Next, Shell};
use crate::system::Request;

impl Shell {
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
            by_keys: false,
            anchor,
        });
        if self.panel_has_keys() {
            self.menu_start();
        }
    }

    /// Opened by keys, a menu has a row lit from the start: what is chosen, or the first.
    pub fn menu_start(&mut self) {
        let Some(open) = &mut self.menu.open else { return };
        let chosen = open.level().iter().position(|node| node.toggle == Some(Toggle::Radio(true)) && node.selectable());
        (open.highlighted, open.by_keys) = (chosen, chosen.is_some());
        if chosen.is_none() {
            self.menu_step(1);
        }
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
        self.open_menu(name.to_string(), format!("shell:{name}"), String::new(), root, anchor);
    }

    /// Other words in the open menu, which stays where it is.
    pub fn reword_menu(&mut self, root: MenuNode) {
        if let Some(open) = &mut self.menu.open {
            open.root = root;
        }
    }

    pub fn close_menu(&mut self) -> bool {
        let was_open = self.menu.is_open();
        self.menu.close();
        was_open
    }

    pub fn tick_menu(&mut self, dt_ms: f32) -> Next {
        let (font, size, zone) = (self.theme.font.clone(), self.theme.font_size, self.zone);
        let zone = zone.to_f32();
        Next::moving(self.menu.tick_in(dt_ms, &font, size, zone))
    }

    pub fn menu_at(&self, point: Point) -> Option<usize> {
        self.menu.row_at(point)
    }

    pub fn menu_contains(&self, point: Point) -> bool {
        if !self.menu.visible() {
            return false;
        }
        let r = self.menu.rect;
        point.x >= r[0] as f64
            && point.x <= (r[0] + r[2]) as f64
            && point.y >= r[1] as f64
            && point.y <= (r[1] + r[3]) as f64
    }

    /// A press while a menu is open: its item, or closed from outside.
    pub fn menu_press(&mut self, point: Point) {
        match self.menu_at(point) {
            Some(index) => self.menu_activate(index),
            None if !self.menu_contains(point) => {
                self.close_menu();
            }
            None => {}
        }
    }

    pub fn menu_hover(&mut self, point: Point) {
        let index = self.menu_at(point);
        if let Some(open) = &mut self.menu.open {
            open.by_keys &= open.highlighted == index;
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

        let (key, bus, path, id) = (open.key.clone(), open.bus.clone(), open.path.clone(), node.id);
        if bus == crate::drawer::PIN_MENU {
            self.close_menu();
            return self.toggle_pin(&key);
        }
        if bus == "shell:workspace" {
            return self.ask(Request::WorkspaceMenu(id));
        }
        if let Some(name) = bus.strip_prefix("shell:") {
            let name = name.to_string();
            self.close_menu();
            self.choice_made(&name, id.max(0) as usize);
            return;
        }
        self.close_menu();
        self.close_orb();
        self.ask(Request::MenuEvent { bus, path, id });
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
            open.by_keys = true;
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
        self.menu.draw(&self.theme.font, self.theme.font_size, panels, runs);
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
