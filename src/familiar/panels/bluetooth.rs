//! The Bluetooth selector, laid out from `Bluetooth.spec.json`.

use std::collections::HashSet;
use std::time::Duration;

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::renderer::orb::Corner;
use crate::services::bluez::{BtRequest, Group};
use crate::hud::canvas::Canvas;
use crate::familiar::card::{Panel, Target};
use crate::familiar::sample::{BtState, Source};
use crate::familiar::panels::{self, HeadEnd};
use crate::hud::widgets::{self, Style, hex, over};
use crate::state::SpatilState;

const CONNECTED_ROW: f32 = 54.0;
const ROW: f32 = 48.0;
/// Where a row's name starts, card-relative: the list's text edge.
const LIST_TEXT: f32 = 72.0;
const DISCOVERY_CHECK: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Absent,
    ConnectedLabel,
    Connected,
    PairedLabel,
    Paired(usize),
    NearbyLabel,
    Nearby(usize),
    NearbyEmpty,
    Links,
    Foot,
}

/// One drawn device, from BlueZ or the demo.
struct Row {
    /// Into `bt.devices` when Live, `demo.bluetooth` otherwise.
    index: usize,
    /// The BlueZ object path when Live.
    path: Option<String>,
    name: String,
    icon: &'static str,
    connected: bool,
    detail: String,
    action: &'static str,
    enabled: bool,
}

fn group_of(state: BtState) -> Group {
    match state {
        BtState::Connected => Group::Connected,
        BtState::Paired => Group::Paired,
        BtState::Nearby => Group::Nearby,
    }
}

impl SpatilState {
    fn bt_on(&self) -> bool {
        self.control_data().bluetooth_on
    }

    fn bt_rows(&self, state: BtState) -> Vec<Row> {
        if self.panel_source(Panel::Bluetooth) == Source::Live
            && let Some(bt) = self.bt.as_ref()
        {
            let playing: HashSet<String> = self.sound.as_ref().map(|s| s.bluez_playing.iter().cloned().collect()).unwrap_or_default();
            return bt
                .devices
                .iter()
                .enumerate()
                .filter(|(_, d)| d.group() == Some(group_of(state)))
                .map(|(index, d)| {
                    let (action, enabled) = bt.action(d);
                    Row {
                        index,
                        path: Some(d.path.clone()),
                        name: d.label(),
                        icon: d.icon().name(),
                        connected: d.connected,
                        detail: d.detail(&playing),
                        action,
                        enabled,
                    }
                })
                .collect();
        }
        self.demo
            .devices(state)
            .into_iter()
            .map(|(index, d)| Row {
                index,
                path: None,
                name: d.name.clone(),
                icon: d.icon,
                connected: d.state == BtState::Connected,
                detail: d.detail().to_string(),
                action: d.action(),
                enabled: true,
            })
            .collect()
    }

    /// Empty groups drop out with their label (the stage-2 rule for the current network);
    /// Nearby keeps its label, with the empty line when nothing is found.
    fn bt_sections(&self) -> Vec<(Section, f32)> {
        let mut s = vec![(Section::Head, 40.0)];
        if self.panel_source(Panel::Bluetooth) == Source::Absent {
            s.push((Section::Absent, widgets::EMPTY_ROW));
        } else if self.bt_on() {
            let connected = self.bt_rows(BtState::Connected).len();
            let paired = self.bt_rows(BtState::Paired).len();
            let nearby = self.bt_rows(BtState::Nearby).len();
            let mut first = true;
            let mut label = |s: &mut Vec<(Section, f32)>, section| {
                s.push((section, if first { 15.0 } else { 17.0 }));
                first = false;
            };
            if connected > 0 {
                label(&mut s, Section::ConnectedLabel);
                s.push((Section::Connected, CONNECTED_ROW * connected as f32 + (connected - 1) as f32));
            }
            if paired > 0 {
                label(&mut s, Section::PairedLabel);
                s.extend((0..paired).map(|i| (Section::Paired(i), ROW)));
            }
            label(&mut s, Section::NearbyLabel);
            if nearby == 0 {
                s.push((Section::NearbyEmpty, widgets::EMPTY_ROW));
            }
            s.extend((0..nearby).map(|i| (Section::Nearby(i), ROW)));
            s.push((Section::Links, 28.0));
        }
        s.push((Section::Foot, 56.0));
        s
    }

    pub fn bluetooth_height(&self) -> f32 {
        panels::height(&self.bt_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), 12.0)
    }

    fn bt_head(&self) -> HeadEnd<'static> {
        if self.panel_source(Panel::Bluetooth) == Source::Absent {
            HeadEnd::None
        } else if self.control_data().bluetooth_blocked {
            HeadEnd::DisabledSwitch
        } else {
            HeadEnd::Switch("bluetooth", self.bt_on())
        }
    }

    fn bt_searching(&self) -> bool {
        match self.panel_source(Panel::Bluetooth) {
            Source::Live => self.bt.as_ref().is_some_and(|b| b.searching()),
            _ => true,
        }
    }

    pub fn draw_bluetooth(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        self.card.bt_drawn.clear();
        let mut row = 0usize;
        for (section, top, h) in panels::place(corner, card, &self.bt_sections(), Section::Foot, 12.0) {
            match section {
                Section::Head => {
                    let end = self.bt_head();
                    self.panel_head(c, x0, top, "Bluetooth", end);
                }
                Section::Absent => widgets::empty_line(c, "empty", x0 + LIST_TEXT, top, "No Bluetooth adapter"),
                Section::ConnectedLabel => {
                    let pad = if h > 15.0 { 2.0 } else { 0.0 };
                    widgets::section_label(c, "connected", x0 + 18.0, top + pad, x0 + 362.0, "Connected", true, None);
                }
                Section::PairedLabel => {
                    widgets::section_label(c, "paired", x0 + 18.0, top + 2.0, x0 + 362.0, "Paired", true, None);
                }
                Section::NearbyLabel => {
                    let pad = if h > 15.0 { 2.0 } else { 0.0 };
                    let searching = self.bt_searching().then_some("Searching");
                    widgets::section_label(c, "nearby", x0 + 18.0, top + pad, x0 + 362.0, "Nearby", true, searching);
                }
                Section::NearbyEmpty => widgets::empty_line(c, "nearby.empty", x0 + LIST_TEXT, top, "No devices found nearby"),
                Section::Connected => {
                    c.plate("connected.group", [x0 + 16.0, top, 348.0, h], 14.0, hex("#1D2128"));
                    for (n, device) in self.bt_rows(BtState::Connected).iter().enumerate() {
                        let y = top + (CONNECTED_ROW + 1.0) * n as f32;
                        if n > 0 {
                            // rgba(255,255,255,.06) over the group's #1D2128
                            c.plate(&format!("connected.divider.{}", n - 1), [x0 + 72.0, y - 1.0, 280.0, 1.0], 0.0, over("#FFFFFF", 0.06, "#1D2128"));
                        }
                        self.bt_row(c, row, x0, y, CONNECTED_ROW, device, "#2B3037");
                        row += 1;
                    }
                }
                Section::Paired(i) | Section::Nearby(i) => {
                    let state = if matches!(section, Section::Paired(_)) { BtState::Paired } else { BtState::Nearby };
                    if let Some(device) = self.bt_rows(state).into_iter().nth(i) {
                        self.bt_row(c, row, x0, top, ROW, &device, "#1D2128");
                        row += 1;
                    }
                }
                Section::Links => self.text_link(c, "settings", "Bluetooth settings", x0 + 360.0, top, Target::BluetoothSettings),
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
    }

    /// One device row: a chip with its icon, name and detail, and the action button.
    #[allow(clippy::too_many_arguments)]
    fn bt_row(&mut self, c: &mut Canvas, n: usize, x0: f32, top: f32, h: f32, device: &Row, button: &'static str) {
        let connected = device.connected;
        let chip_y = top + (h - 32.0) * 0.5;
        c.plate(&format!("dev.{n}.chip"), [x0 + 28.0, chip_y, 32.0, 32.0], 16.0, hex(if connected { "#4A90E2" } else { "#2B3037" }));
        // The design draws a connected device's glyph in #F2F4F8 and the rest in #C9CFD8.
        let own = if crate::hud::icons::markup(device.icon).is_some_and(|m| m.contains("#F2F4F8")) { "#F2F4F8" } else { "#C9CFD8" };
        let want = if connected { "#F2F4F8" } else { "#C9CFD8" };
        c.icon_with(&format!("dev.{n}.icon"), device.icon, x0 + 35.5, chip_y + 7.5, &[(own, want)]);
        let pad = if connected { 10.0 } else { 12.0 };
        let w = c.measure(device.action, 12.0, 500, 0.0) + pad * 2.0;
        let rect = [x0 + 352.0 - w, top + (h - 30.0) * 0.5, w, 30.0];
        let room = rect[0] - 8.0 - (x0 + LIST_TEXT);
        let text_top = top + (h - 33.0) * 0.5;
        let weight = if connected { 500 } else { 400 };
        let (name, _) = crate::hud::text::fit(&device.name, &c.font, 13.0, weight, room);
        c.text(&format!("dev.{n}.name"), &name, x0 + LIST_TEXT, text_top, 13.0, weight, 0.0, hex("#F2F4F8"));
        let (detail, _) = crate::hud::text::fit(&device.detail, &c.font, 11.5, 400, room);
        c.text(&format!("dev.{n}.detail"), &detail, x0 + LIST_TEXT, text_top + 18.0, 11.5, 400, 0.0, hex("#9AA3AF"));
        let target = Target::Bluetooth(device.index);
        if let Some(path) = &device.path {
            self.card.bt_drawn.insert(device.index, path.clone());
        }
        let hover = device.enabled && self.hovering(&target);
        widgets::button(c, &format!("dev.{n}.action"), rect, 9.0, Style::Icon(Some(button)), device.action, 12.0, 500, hover);
        if device.enabled {
            self.card.hits.push(target, rect);
        }
    }

    pub fn bluetooth_activate(&mut self, target: Target) {
        match target {
            Target::HeadSwitch => self.set_bluetooth_powered(!self.bt_on()),
            Target::Bluetooth(index) if self.panel_source(Panel::Bluetooth) == Source::Live => self.bluetooth_device_action(index),
            Target::Bluetooth(index) => self.demo.bluetooth_action(index),
            Target::BluetoothSettings => self.launch_bluetooth_settings(),
            _ => {}
        }
    }

    /// Disconnect, Connect or Pair; the button turns "Connecting…"/"Pairing…" at once.
    fn bluetooth_device_action(&mut self, index: usize) {
        let Some(drawn) = self.card.bt_drawn.get(&index).cloned() else { return };
        let Some(bt) = self.bt.as_mut() else { return };
        let Some(device) = bt.devices.iter().find(|d| d.path == drawn) else { return };
        if bt.pending.contains_key(&device.path) {
            return;
        }
        let path = device.path.clone();
        // The worker marks it pending and publishes before calling, so the button turns at once.
        let request = match device.group() {
            Some(Group::Connected) => BtRequest::Disconnect(path),
            Some(Group::Paired) => BtRequest::Connect(path),
            _ => BtRequest::Pair(path),
        };
        self.bluetooth_request(request);
    }

    fn launch_bluetooth_settings(&mut self) {
        let id = crate::familiar::module::ModuleId::Bluetooth;
        match crate::familiar::launch::resolve(&id, &self.config.shell) {
            Some(command) => {
                if crate::familiar::launch::spawn(&command) {
                    self.expect_centred_window();
                    self.close_orb();
                }
            }
            None => tracing::warn!("{}", crate::familiar::launch::describe_missing(&id)),
        }
    }

    /// StartDiscovery now; StopDiscovery once the panel is no longer on top.
    pub fn on_bluetooth_panel_opened(&mut self) {
        if self.fixture.is_some() || self.bt_requests.is_none() {
            return;
        }
        self.bluetooth_request(BtRequest::StartDiscovery);
        if self.bt_discovery.is_some() {
            return;
        }
        let timer = Timer::from_duration(DISCOVERY_CHECK);
        let token = self.loop_handle.insert_source(timer, |_, _, state: &mut SpatilState| {
            if state.orb_expanded() && state.card.top() == Panel::Bluetooth {
                TimeoutAction::ToDuration(DISCOVERY_CHECK)
            } else {
                state.bluetooth_request(BtRequest::StopDiscovery);
                state.bt_discovery = None;
                TimeoutAction::Drop
            }
        });
        match token {
            Ok(token) => self.bt_discovery = Some(token),
            Err(err) => tracing::warn!("could not start the Bluetooth discovery timer: {err}"),
        }
    }
}
