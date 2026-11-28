//! The Bluetooth selector, laid out from `Bluetooth.spec.json`.

use crate::renderer::orb::Corner;
use crate::shell::canvas::Canvas;
use crate::shell::card::Target;
use crate::shell::demo::{BtDevice, BtState};
use crate::shell::panels::{self, HeadEnd};
use crate::shell::widgets::{self, Style, hex, over};
use crate::state::SpatilState;

const CONNECTED_ROW: f32 = 54.0;
const ROW: f32 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    ConnectedLabel,
    Connected,
    PairedLabel,
    Paired(usize),
    NearbyLabel,
    Nearby(usize),
    Links,
    Foot,
}

impl SpatilState {
    fn bt_on(&self) -> bool {
        self.control_data().bluetooth_on
    }

    /// Empty groups drop out with their label (the stage-2 rule for the current network);
    /// Nearby keeps its label, since it is always searching.
    fn bt_sections(&self) -> Vec<(Section, f32)> {
        let mut s = vec![(Section::Head, 40.0)];
        if self.bt_on() {
            let connected = self.demo.devices(BtState::Connected).len();
            let paired = self.demo.devices(BtState::Paired).len();
            let nearby = self.demo.devices(BtState::Nearby).len();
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
            s.extend((0..nearby).map(|i| (Section::Nearby(i), ROW)));
            s.push((Section::Links, 28.0));
        }
        s.push((Section::Foot, 56.0));
        s
    }

    pub fn bluetooth_height(&self) -> f32 {
        panels::height(&self.bt_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), 12.0)
    }

    pub fn draw_bluetooth(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        let on = self.bt_on();
        let mut row = 0usize;
        for (section, top, h) in panels::place(corner, card, &self.bt_sections(), Section::Foot, 12.0) {
            match section {
                Section::Head => self.panel_head(c, x0, top, "Bluetooth", HeadEnd::Switch("bluetooth", on)),
                Section::ConnectedLabel => {
                    let pad = if h > 15.0 { 2.0 } else { 0.0 };
                    widgets::section_label(c, "connected", x0 + 18.0, top + pad, x0 + 362.0, "Connected", true, None);
                }
                Section::PairedLabel => {
                    widgets::section_label(c, "paired", x0 + 18.0, top + 2.0, x0 + 362.0, "Paired", true, None);
                }
                Section::NearbyLabel => {
                    let pad = if h > 15.0 { 2.0 } else { 0.0 };
                    widgets::section_label(c, "nearby", x0 + 18.0, top + pad, x0 + 362.0, "Nearby", true, Some("Searching"));
                }
                Section::Connected => {
                    c.plate("connected.group", [x0 + 16.0, top, 348.0, h], 14.0, hex("#1D2128"));
                    let devices: Vec<(usize, BtDevice)> =
                        self.demo.devices(BtState::Connected).into_iter().map(|(i, d)| (i, d.clone())).collect();
                    for (n, (index, device)) in devices.iter().enumerate() {
                        let y = top + (CONNECTED_ROW + 1.0) * n as f32;
                        if n > 0 {
                            // rgba(255,255,255,.06) over the group's #1D2128
                            c.plate(&format!("connected.divider.{}", n - 1), [x0 + 72.0, y - 1.0, 280.0, 1.0], 0.0, over("#FFFFFF", 0.06, "#1D2128"));
                        }
                        self.bt_row(c, row, x0, y, CONNECTED_ROW, *index, device, "#2B3037");
                        row += 1;
                    }
                }
                Section::Paired(i) | Section::Nearby(i) => {
                    let state = if matches!(section, Section::Paired(_)) { BtState::Paired } else { BtState::Nearby };
                    let found = self.demo.devices(state).get(i).map(|(index, d)| (*index, (*d).clone()));
                    if let Some((index, device)) = found {
                        self.bt_row(c, row, x0, top, ROW, index, &device, "#1D2128");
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
    fn bt_row(&mut self, c: &mut Canvas, n: usize, x0: f32, top: f32, h: f32, index: usize, device: &BtDevice, button: &'static str) {
        let connected = device.state == BtState::Connected;
        let chip_y = top + (h - 32.0) * 0.5;
        c.plate(&format!("dev.{n}.chip"), [x0 + 28.0, chip_y, 32.0, 32.0], 16.0, hex(if connected { "#4A90E2" } else { "#2B3037" }));
        // The design draws a connected device's glyph in #F2F4F8 and the rest in #C9CFD8.
        let own = if crate::shell::icons::markup(device.icon).is_some_and(|m| m.contains("#F2F4F8")) { "#F2F4F8" } else { "#C9CFD8" };
        let want = if connected { "#F2F4F8" } else { "#C9CFD8" };
        c.icon_with(&format!("dev.{n}.icon"), device.icon, x0 + 35.5, chip_y + 7.5, &[(own, want)]);
        let text_top = top + (h - 33.0) * 0.5;
        let weight = if connected { 500 } else { 400 };
        c.text(&format!("dev.{n}.name"), &device.name, x0 + 72.0, text_top, 13.0, weight, 0.0, hex("#F2F4F8"));
        c.text(&format!("dev.{n}.detail"), device.detail(), x0 + 72.0, text_top + 18.0, 11.5, 400, 0.0, hex("#9AA3AF"));
        let label = device.action();
        let pad = if connected { 10.0 } else { 12.0 };
        let w = c.measure(label, 12.0, 500, 0.0) + pad * 2.0;
        let rect = [x0 + 352.0 - w, top + (h - 30.0) * 0.5, w, 30.0];
        let target = Target::Bluetooth(index);
        let hover = self.hovering(&target);
        widgets::button(c, &format!("dev.{n}.action"), rect, 9.0, Style::Icon(Some(button)), label, 12.0, 500, hover);
        self.card.hits.push(target, rect);
    }

    pub fn bluetooth_activate(&mut self, target: Target) {
        match target {
            Target::HeadSwitch => self.set_bluetooth_powered(!self.bt_on()),
            Target::Bluetooth(index) => self.demo.bluetooth_action(index),
            Target::BluetoothSettings => self.card_note("Bluetooth settings"),
            _ => {}
        }
    }
}
