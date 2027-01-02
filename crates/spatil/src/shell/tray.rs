
use std::sync::mpsc::{Sender as StdSender, channel};

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel as calloop_channel};

use smithay::utils::{Logical, Point};
use spatil_services::tray::menu::{DbusMenuNode, DbusToggle};
use spatil_services::tray::{TrayEvent, TrayItem, TrayRequest, TrayRole, TrayStatus};
use spatil_hud::menu::{MenuNode, Toggle};

use crate::input::drag::{BTN_MIDDLE, BTN_RIGHT};
use crate::shell::module::{self, ModuleAction, ModuleId, ModuleState};
use crate::state::SpatilState;

#[derive(Default)]
pub struct Tray {
    pub role: TrayRole,
    items: Vec<TrayItem>,
    requests: Option<StdSender<TrayRequest>>,
    stale_icons: Vec<String>,
    /// Something of it looks different since this was last asked.
    changed: bool,
}

impl Tray {
    pub fn attach(&mut self, requests: Option<StdSender<TrayRequest>>) {
        self.requests = requests;
    }

    pub fn items(&self) -> &[TrayItem] {
        &self.items
    }

    pub fn visible_items(&self) -> impl Iterator<Item = &TrayItem> {
        self.items.iter().filter(|item| item.visible())
    }

    pub fn request(&self, request: TrayRequest) {
        let Some(tx) = &self.requests else {
            return;
        };
        if tx.send(request).is_err() {
            tracing::debug!("tray request channel closed");
        }
    }

    /// Takes out the items `gone` is true for.
    fn drop_items(&mut self, gone: impl Fn(&TrayItem) -> bool) {
        let before = self.items.len();
        self.items.retain(|item| !gone(item));
        self.changed |= self.items.len() != before;
    }

    fn apply(&mut self, event: TrayEvent) -> Option<TrayRequest> {
        match event {
            // Routed to SpatilState before it reaches here; see `init_tray`.
            TrayEvent::Menu { .. } => None,
            TrayEvent::Unavailable => {
                self.role = TrayRole::Unavailable;
                self.drop_items(|_| true);
                None
            }
            TrayEvent::Role(role) => {
                self.role = role;
                None
            }
            TrayEvent::Discovered { bus, path } => {
                let key = format!("{bus}{path}");
                (!self.items.iter().any(|item| item.key == key))
                    .then_some(TrayRequest::Refresh { bus, path })
            }
            TrayEvent::Changed(sender) => self
                .items
                .iter()
                .find(|item| item.answers_to(&sender))
                .map(|item| TrayRequest::Refresh {
                    bus: item.bus.clone(),
                    path: item.path.clone(),
                }),
            TrayEvent::OwnerLost(name) => {
                // Said of every program that leaves the bus.
                self.drop_items(|item| item.answers_to(&name));
                None
            }
            TrayEvent::Updated(item) => {
                match self.items.iter_mut().find(|existing| existing.key == item.key) {
                    Some(existing) => {
                        if existing.pixels() != item.pixels() {
                            self.stale_icons.push(item.key.clone());
                        }
                        self.changed |= *existing != *item;
                        *existing = *item;
                    }
                    None => {
                        tracing::info!(
                            "tray item appeared: {} ({})",
                            if item.title.is_empty() { &item.id } else { &item.title },
                            item.key
                        );
                        self.changed = true;
                        self.items.push(*item);
                    }
                }
                None
            }
            TrayEvent::Removed(key) => {
                self.drop_items(|item| item.key == key);
                None
            }
        }
    }
}

pub fn init_tray(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<StdSender<TrayRequest>> {
    let (event_tx, event_rx) = calloop_channel::<TrayEvent>();

    let inserted = loop_handle.insert_source(event_rx, |event, _, state: &mut SpatilState| {
        let Event::Msg(event) = event else {
            return;
        };
        if let TrayEvent::Menu { key, root } = event {
            state.wake("the tray");
            state.present_tray_menu(key, menu_node(*root));
            return;
        }
        if let Some(followup) = state.tray.apply(event) {
            state.tray.request(followup);
        }
        if std::mem::take(&mut state.tray.changed) {
            state.wake("the tray");
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the tray event source: {err}; system tray disabled");
        return None;
    }

    spatil_services::tray::spawn(event_tx)
}

fn menu_node(node: DbusMenuNode) -> MenuNode {
    MenuNode {
        id: node.id,
        label: node.label,
        enabled: node.enabled,
        separator: node.separator,
        toggle: node.toggle.map(|toggle| match toggle {
            DbusToggle::Checkmark(on) => Toggle::Checkmark(on),
            DbusToggle::Radio(on) => Toggle::Radio(on),
        }),
        submenu: node.submenu,
        children: node.children.into_iter().map(menu_node).collect(),
    }
}

impl SpatilState {
    pub fn shell_modules(&self) -> Vec<ModuleState> {
        let mut modules: Vec<ModuleState> = [
            self.network.as_ref(),
            self.bluetooth.as_ref(),
            self.audio.as_ref(),
            self.battery.as_ref(),
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
        modules.extend(
            self.tray
            .visible_items()
            .map(|item| {
                let mut module = ModuleState::new(ModuleId::Tray(item.key.clone()));
                module.icon = item.pixmap.clone().map(std::sync::Arc::new);
                module.label = item.title.clone();
                module.tooltip = if item.tooltip.is_empty() {
                    item.title.clone()
                } else {
                    item.tooltip.clone()
                };
                module.urgent = item.status == TrayStatus::NeedsAttention;
                module
            }),
        );
        module::order(&mut modules);
        modules
    }

    /// Uploads the modules' icons, and drops those of modules that are gone.
    pub fn sync_module_icons(&mut self, modules: &[ModuleState]) {
        for key in std::mem::take(&mut self.tray.stale_icons) {
            self.wgpu_state.hud.remove_tray_icon(&ModuleId::Tray(key).key());
        }

        if !self.wgpu_state.hud.tray_icons.is_empty() {
            let live: Vec<String> = modules.iter().map(|m| m.id.key()).collect();
            let others = ["dest:", "app:", crate::capture::sharing::KEY];
            self.wgpu_state.hud.tray_icons
                .retain(|key, _| others.iter().any(|kind| key.starts_with(kind)) || live.iter().any(|k| k == key));
        }

        for module in modules.iter().filter(|m| m.drawable()) {
            let key = module.id.key();
            if self.wgpu_state.hud.has_tray_icon(&key) {
                continue;
            }
            let Some(icon) = &module.icon else { continue };
            self.wgpu_state.hud.upload_tray_icon(key, icon.width, icon.height, &icon.bgra);
        }
    }

    fn tray_address(&self, key: &str) -> Option<(String, String)> {
        self.tray
            .items()
            .iter()
            .find(|item| item.key == key)
            .map(|item| (item.bus.clone(), item.path.clone()))
    }

    pub fn module_action(
        &mut self,
        id: &ModuleId,
        action: ModuleAction,
        point: Point<f64, Logical>,
    ) -> bool {
        let ModuleId::Tray(key) = id else {
            if action == ModuleAction::Activate || action == ModuleAction::Context {
                self.launch_module(id);
            }
            return true;
        };
        let Some((bus, path)) = self.tray_address(key) else {
            return false;
        };
        let (x, y) = (point.x as i32, point.y as i32);
        let request = match action {
            ModuleAction::Activate => TrayRequest::Activate { bus, path, x, y },
            ModuleAction::Secondary => TrayRequest::SecondaryActivate { bus, path, x, y },
            // Prefer drawing the menu ourselves; ContextMenu asks the application
            // to draw its own, which it cannot do usefully over a 3D compositor.
            ModuleAction::Context => match self.tray_menu_path(key) {
                Some(menu_path) => {
                    self.pending_menu = self.shell.module_rect(id);
                    TrayRequest::FetchMenu { bus, path: menu_path, key: key.clone() }
                }
                None => TrayRequest::ContextMenu { bus, path, x, y },
            },
            ModuleAction::ScrollUp => TrayRequest::Scroll { bus, path, delta: -1 },
            ModuleAction::ScrollDown => TrayRequest::Scroll { bus, path, delta: 1 },
        };
        self.tray.request(request);
        true
    }

    fn tray_menu_path(&self, key: &str) -> Option<String> {
        self.tray
            .visible_items()
            .find(|item| item.key == key)
            .and_then(|item| item.menu.clone())
            .filter(|path| path != "/")
    }

    pub fn present_tray_menu(&mut self, key: String, root: MenuNode) {
        let anchor = self
            .pending_menu
            .take()
            .or_else(|| {
                self.shell
                    .module_slots
                    .iter()
                    .find(|(slot, _)| slot.key() == key)
                    .map(|(_, rect)| *rect)
            })
            .unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let Some((bus, _)) = self.tray_address(&key) else {
            return;
        };
        let Some(path) = self.tray_menu_path(&key) else {
            return;
        };
        self.shell.open_menu(key, bus, path, root, anchor);
    }

    pub fn send_menu_event(&mut self, bus: String, path: String, id: i32) {
        self.tray.request(TrayRequest::MenuEvent { bus, path, id });
    }

    pub fn module_press(&mut self, point: Point<f64, Logical>, button: u32) -> bool {
        let Some(id) = self.shell.module_at(self.hud_point(point)) else {
            return false;
        };
        let at = self.hud_point(point);
        self.shell.card_holds(at);
        let action = match button {
            BTN_RIGHT => ModuleAction::Context,
            BTN_MIDDLE => ModuleAction::Secondary,
            _ => ModuleAction::Activate,
        };
        self.module_action(&id, action, point)
    }

    pub fn module_scroll(&mut self, point: Point<f64, Logical>, delta: i32) -> bool {
        let Some(id) = self.shell.module_at(self.hud_point(point)) else {
            return false;
        };
        let action = if delta < 0 { ModuleAction::ScrollUp } else { ModuleAction::ScrollDown };
        self.module_action(&id, action, point)
    }

    pub fn tray_activate_index(&mut self, index: usize) -> bool {
        let Some((bus, path)) = self
            .tray
            .visible_items()
            .nth(index)
            .map(|item| (item.bus.clone(), item.path.clone()))
        else {
            return false;
        };
        self.tray.request(TrayRequest::Activate { bus, path, x: 0, y: 0 });
        true
    }
}

fn print_menu(node: &DbusMenuNode, depth: usize) {
    let indent = "  ".repeat(depth);
    for child in &node.children {
        if child.separator {
            println!("{indent}---");
            continue;
        }
        let mut marks = Vec::new();
        if child.submenu {
            marks.push("submenu".to_string());
        }
        if let Some(toggle) = child.toggle {
            marks.push(format!("{toggle:?}"));
        }
        if !child.enabled {
            marks.push("disabled".to_string());
        }
        let suffix = if marks.is_empty() {
            String::new()
        } else {
            format!("  [{}]", marks.join(", "))
        };
        println!("{indent}{:?} (id {}){suffix}", child.label, child.id);
        print_menu(child, depth + 1);
    }
}

pub fn probe() {
    use std::time::{Duration, Instant};

    let (event_tx, event_rx) = calloop_channel::<TrayEvent>();
    let (_request_tx, request_rx) = channel::<TrayRequest>();
    let (report_tx, report_rx) = channel::<TrayEvent>();

    std::thread::spawn(move || spatil_services::tray::bus::run(event_tx, request_rx));
    std::thread::spawn(move || {
        let mut event_loop = smithay::reexports::calloop::EventLoop::<Vec<TrayEvent>>::try_new()
            .expect("probe event loop");
        event_loop
            .handle()
            .insert_source(event_rx, |event, _, out: &mut Vec<TrayEvent>| {
                if let Event::Msg(msg) = event {
                    out.push(msg);
                }
            })
            .expect("probe source");
        let mut drained = Vec::new();
        loop {
            if event_loop
                .dispatch(Duration::from_millis(200), &mut drained)
                .is_err()
            {
                break;
            }
            for event in drained.drain(..) {
                if report_tx.send(event).is_err() {
                    return;
                }
            }
        }
    });

    let mut tray = Tray::default();
    let deadline = Instant::now() + Duration::from_secs(20);
    println!("PROBE: watching the session bus for tray activity");
    while Instant::now() < deadline {
        let Ok(event) = report_rx.recv_timeout(Duration::from_millis(500)) else {
            continue;
        };
        match &event {
            TrayEvent::Role(role) => println!("PROBE: role={}", role.as_str()),
            TrayEvent::Unavailable => println!("PROBE: role=unavailable"),
            TrayEvent::Discovered { bus, path } => println!("PROBE: discovered {bus}{path}"),
            TrayEvent::Removed(key) => println!("PROBE: removed {key}"),
            TrayEvent::Changed(sender) => println!("PROBE: changed {sender}"),
            TrayEvent::OwnerLost(name) => println!("PROBE: owner gone {name}"),
            TrayEvent::Menu { key, root } => {
                println!("PROBE: menu for {key}");
                print_menu(root, 1);
            }
            TrayEvent::Updated(item) => {
                println!(
                    "PROBE: item id={} title={:?} status={} tooltip={:?} pixmap={:?} menu={:?}",
                    item.id,
                    item.title,
                    item.status.as_str(),
                    item.tooltip,
                    item.pixmap.as_ref().map(|p| (p.width, p.height)),
                    item.menu,
                );
                if let Some(menu_path) = item.menu.clone().filter(|p| p != "/") {
                    let connection = pollster::block_on(zbus::Connection::session());
                    if let Ok(connection) = connection {
                        match pollster::block_on(spatil_services::tray::bus::probe_menu(&connection, &item.bus, &menu_path))
                        {
                            Ok(root) => {
                                println!("PROBE: menu {}{menu_path}", item.bus);
                                print_menu(&root, 1);
                            }
                            Err(err) => println!("PROBE: menu unavailable: {err}"),
                        }
                    }
                }
            }
        }
        if let Some(followup) = tray.apply(event) {
            let (bus, path) = followup.address();
            let (bus, path) = (bus.to_string(), path.to_string());
            let connection = pollster::block_on(zbus::Connection::session());
            if let Ok(connection) = connection
                && let Ok(item) = pollster::block_on(spatil_services::tray::bus::read_item(&connection, &bus, &path))
            {
                println!(
                    "PROBE: item id={} title={:?} status={} tooltip={:?} pixmap={:?} menu={:?}",
                    item.id,
                    item.title,
                    item.status.as_str(),
                    item.tooltip,
                    item.pixmap.as_ref().map(|p| (p.width, p.height)),
                    item.menu,
                );
                if let Some(menu_path) = item.menu.clone().filter(|p| p != "/") {
                    match pollster::block_on(spatil_services::tray::bus::probe_menu(&connection, &item.bus, &menu_path)) {
                        Ok(root) => {
                            println!("PROBE: menu {}{menu_path}", item.bus);
                            print_menu(&root, 1);
                        }
                        Err(err) => println!("PROBE: menu unavailable: {err}"),
                    }
                }
                tray.apply(TrayEvent::Updated(Box::new(item)));
            }
        }
        println!("PROBE: tracking {} item(s)", tray.items().len());
    }
    println!("PROBE: done");
}

impl SpatilState {
    pub fn tray_report(&self) -> serde_json::Value {
        serde_json::json!({
            "role": self.tray.role.as_str(),
            "count": self.tray.items().len(),
            "visible": self.tray.visible_items().count(),
            "items": self
                .tray
                .items()
                .iter()
                .map(|item| {
                    serde_json::json!({
                        "key": item.key,
                        "id": item.id,
                        "title": item.title,
                        "status": item.status.as_str(),
                        "icon_name": item.icon_name,
                        "pixmap": item.pixmap.as_ref().map(|p| [p.width, p.height]),
                        "has_menu": item.menu.is_some(),
                    })
                })
                .collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
#[path = "../tests/shell/tray.rs"]
mod tests;
