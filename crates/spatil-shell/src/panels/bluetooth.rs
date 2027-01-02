//! The Bluetooth selector.

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::tone::Tone;
use spatil_hud::widgets::{self, Style, over};
use spatil_hud::size::{LINE, corner, height, pad, text};

use crate::card::{Panel, Target};
use crate::sample::{BtState, Source};
use crate::panels::{self, HeadEnd};
use crate::Shell;
use crate::system::Request;

const CONNECTED_ROW: f32 = 54.0;
const ROW: f32 = 48.0;
/// Where a row's name starts, card-relative: the list's text edge.
const LIST_TEXT: f32 = 72.0;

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

/// One drawn device, from the system or the demo.
struct Row {
    /// Into `system.bluetooth.devices` when Live, `demo.bluetooth` otherwise.
    index: usize,
    /// What the system calls the device, when Live.
    id: Option<String>,
    name: String,
    icon: &'static str,
    connected: bool,
    detail: String,
    action: &'static str,
    enabled: bool,
}

impl Shell {
    fn bt_on(&self) -> bool {
        self.control_data().bluetooth_on
    }

    fn bt_rows(&self, state: BtState) -> Vec<Row> {
        if self.panel_source(Panel::Bluetooth) == Source::Live {
            return self
                .system
                .bluetooth
                .devices
                .iter()
                .enumerate()
                .filter(|(_, d)| d.group == state)
                .map(|(index, d)| Row {
                    index,
                    id: Some(d.id.clone()),
                    name: d.name.clone(),
                    icon: d.icon,
                    connected: d.connected,
                    detail: d.detail.clone(),
                    action: d.action,
                    enabled: d.enabled,
                })
                .collect();
        }
        self.demo
            .devices(state)
            .into_iter()
            .map(|(index, d)| Row {
                index,
                id: None,
                name: d.name.clone(),
                icon: d.icon,
                connected: d.state == BtState::Connected,
                detail: d.detail().to_string(),
                action: d.action(),
                enabled: true,
            })
            .collect()
    }

    /// Empty groups drop out with their label;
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
            Source::Live => self.system.bluetooth.searching,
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
                    widgets::section_label(c, "connected", x0 + pad::LABEL, top + pad, x0 + 362.0, "Connected", true, None);
                }
                Section::PairedLabel => {
                    widgets::section_label(c, "paired", x0 + pad::LABEL, top + 2.0, x0 + 362.0, "Paired", true, None);
                }
                Section::NearbyLabel => {
                    let pad = if h > 15.0 { 2.0 } else { 0.0 };
                    let searching = self.bt_searching().then_some("Searching");
                    widgets::section_label(c, "nearby", x0 + pad::LABEL, top + pad, x0 + 362.0, "Nearby", true, searching);
                }
                Section::NearbyEmpty => widgets::empty_line(c, "nearby.empty", x0 + LIST_TEXT, top, "No devices found nearby"),
                Section::Connected => {
                    widgets::group(c, "connected.group", x0, top, h);
                    for (n, device) in self.bt_rows(BtState::Connected).iter().enumerate() {
                        let y = top + (CONNECTED_ROW + 1.0) * n as f32;
                        if n > 0 {
                            // rgba(255,255,255,.06) over the group's #1D2128
                            c.plate(&format!("connected.divider.{}", n - 1), [x0 + 72.0, y - 1.0, 280.0, LINE], 0.0, over(Tone::White, 0.06, Tone::Plate));
                        }
                        self.bt_row(c, row, x0, y, CONNECTED_ROW, device, Tone::Key);
                        row += 1;
                    }
                }
                Section::Paired(i) | Section::Nearby(i) => {
                    let state = if matches!(section, Section::Paired(_)) { BtState::Paired } else { BtState::Nearby };
                    if let Some(device) = self.bt_rows(state).into_iter().nth(i) {
                        self.bt_row(c, row, x0, top, ROW, &device, Tone::Plate);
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
    fn bt_row(&mut self, c: &mut Canvas, n: usize, x0: f32, top: f32, h: f32, device: &Row, button: Tone) {
        let connected = device.connected;
        let chip_y = top + (h - 32.0) * 0.5;
        c.plate(&format!("dev.{n}.chip"), [x0 + 28.0, chip_y, 32.0, 32.0], 16.0, if connected { Tone::Accent } else { Tone::Key });
        // A glyph's own colour differs from file to file.
        let own = if spatil_hud::icons::markup(device.icon).is_some_and(|m| m.contains(Tone::Text.design())) { Tone::Text } else { Tone::Soft };
        let want = if connected { Tone::OnAccent } else { Tone::Soft };
        c.icon_with(&format!("dev.{n}.icon"), device.icon, x0 + 35.5, chip_y + 7.5, &[(own, want)]);
        let pad = if connected { 10.0 } else { 12.0 };
        let w = c.measure(device.action, text::SMALL, 500, 0.0) + pad * 2.0;
        let rect = [x0 + 352.0 - w, top + (h - height::BUTTON) * 0.5, w, height::BUTTON];
        let room = rect[0] - 8.0 - (x0 + LIST_TEXT);
        let text_top = top + (h - 33.0) * 0.5;
        let weight = if connected { 500 } else { 400 };
        let (name, _) = spatil_hud::text::fit(&device.name, &c.font, text::NORMAL, weight, room);
        c.text(&format!("dev.{n}.name"), &name, x0 + LIST_TEXT, text_top, text::NORMAL, weight, 0.0, Tone::Text.rgba());
        let (detail, _) = spatil_hud::text::fit(&device.detail, &c.font, text::DETAIL, 400, room);
        c.text(&format!("dev.{n}.detail"), &detail, x0 + LIST_TEXT, text_top + 18.0, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        let target = Target::Bluetooth(device.index);
        if let Some(id) = &device.id {
            self.card.bt_drawn.insert(device.index, id.clone());
        }
        let hover = device.enabled && self.hovering(&target);
        widgets::button(c, &format!("dev.{n}.action"), rect, corner::BUTTON, Style::Icon(Some(button)), device.action, text::SMALL, 500, hover);
        if device.enabled {
            self.card.hits.push(target, rect);
            self.card.hits.round(rect, corner::BUTTON);
        }
    }

    pub fn bluetooth_activate(&mut self, target: Target) {
        match target {
            Target::HeadSwitch => self.set_bluetooth_powered(!self.bt_on()),
            Target::Bluetooth(index) if self.panel_source(Panel::Bluetooth) == Source::Live => {
                if let Some(id) = self.card.bt_drawn.get(&index).cloned() {
                    self.ask(Request::BluetoothDevice(id));
                }
            }
            Target::Bluetooth(index) => self.demo.bluetooth_action(index),
            Target::BluetoothSettings => self.ask(Request::Launch(crate::module::ModuleId::Bluetooth)),
            _ => {}
        }
    }
}
