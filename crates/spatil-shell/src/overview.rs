//! The control centre's Overview panel.

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::icons::NONE;
use spatil_hud::tone::{Edge, Tone, paint};
use spatil_hud::widgets::{self, Style};
use spatil_hud::size::{corner, pad, text, width};

use crate::card::{Destination, Panel, Slider, Target, Toggle};
use crate::control::ControlData;
use crate::sample::Source;
use crate::Shell;
use crate::sample::{PowerMode, PrivacyRow};
use crate::signs::{IN_A_LINE, Mark};
use crate::system::Request;

const GAP: f32 = 14.0;
const PAD_FAR: f32 = 16.0;
const PAD_NEAR: f32 = 12.0;
/// How far up a muted slider is dragged before it unmutes; less is a hand that shakes.
const TURNED_UP: f32 = 0.02;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// Who is using the microphone, camera or screen, while it is on.
    Signs,
    Tray,
    Destinations,
    Tiles,
    Toggles,
    Sliders,
    Foot,
}

/// Far edge to orb, with each section's height; the tray and brightness drop out when absent,
/// and what is going on, `rows` of it (46 tall, 6 apart), comes above everything.
pub fn sections(data: &ControlData, rows: usize) -> Vec<(Section, f32)> {
    let mut out = Vec::new();
    if rows > 0 {
        out.push((Section::Signs, 46.0 * rows as f32 + 6.0 * (rows - 1) as f32));
    }
    if !data.tray.is_empty() {
        out.push((Section::Tray, 32.0));
    }
    out.push((Section::Destinations, 60.0));
    out.push((Section::Tiles, 124.0));
    out.push((Section::Toggles, 65.0));
    // `padding: 2px 4px 0`, rows 34 tall, 4 apart.
    out.push((Section::Sliders, if data.brightness.is_some() { 74.0 } else { 36.0 }));
    out.push((Section::Foot, 56.0));
    out
}

pub fn height(data: &ControlData, rows: usize) -> f32 {
    let s = sections(data, rows);
    PAD_FAR + s.iter().map(|(_, h)| h).sum::<f32>() + GAP * (s.len() as f32 - 1.0) + PAD_NEAR
}

/// Each section's top: stacked from the far edge for bottom corners, from the orb for top ones.
pub fn tops(corner: Corner, card: [f32; 4], data: &ControlData, rows: usize) -> Vec<(Section, f32)> {
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let mut s = sections(data, rows);
    if !bottom {
        s.reverse();
    }
    let mut y = card[1] + if bottom { PAD_FAR } else { PAD_NEAR };
    s.into_iter()
        .map(|(section, h)| {
            let top = y;
            y += h + GAP;
            (section, top)
        })
        .collect()
}

/// The four tiles to go somewhere. Where there are apps to open, they come first and the Foot's date leads to the
/// calendar instead.
pub fn destinations(apps: bool) -> [Target; 4] {
    if apps {
        [Target::Apps, Target::Destination(Destination::Windows), Target::Destination(Destination::Map), Target::Destination(Destination::Alerts)]
    } else {
        Destination::ALL.map(Target::Destination)
    }
}

pub fn wifi_detail(data: &ControlData) -> String {
    match (&data.current, data.wifi_on) {
        (_, false) => "Off".to_string(),
        (Some(net), true) => net.ssid.clone(),
        (None, true) => "Not connected".to_string(),
    }
}

pub fn battery_detail(battery: &crate::control::Battery) -> String {
    match battery.seconds {
        Some(s) if s > 0 => {
            let (h, m) = (s / 3600, (s % 3600) / 60);
            format!("{}% · {h}h {m}m", battery.percent)
        }
        _ => format!("{}%", battery.percent),
    }
}

/// A tile's width.
const TILE: f32 = 170.0;

impl Shell {
    fn hit(&mut self, c: &mut Canvas, id: &str, target: Target, rect: [f32; 4]) {
        self.hit_area(c, id, target, rect);
    }

    pub fn draw_overview(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, data: &ControlData) {
        let x0 = card[0];
        let rows = self.sign_rows().len();
        for (section, top) in tops(corner, card, data, rows) {
            match section {
                Section::Signs => self.draw_signs(c, x0, top),
                Section::Tray => self.draw_tray(c, x0, top, data),
                Section::Destinations => self.draw_destinations(c, x0, top),
                Section::Tiles => self.draw_tiles(c, x0, top, data),
                Section::Toggles => self.draw_toggles(c, x0, top),
                Section::Sliders => self.draw_sliders(c, x0, top, data),
                Section::Foot => self.draw_foot(c, x0, top, corner, &data.date, true),
            }
        }
    }

    /// A line for each sign without a tile: who sees or hears you, a timer, who keeps the screen awake.
    fn draw_signs(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        use spatil_hud::canvas::{Align, Run};
        use spatil_hud::render::panel::PanelInstance;
        for (i, sign) in self.sign_rows().into_iter().enumerate() {
            let y = top + 52.0 * i as f32;
            let rect = [x0 + pad::CARD, y, width::PLATE, 46.0];
            let watched = sign.mark == Mark::Watched;
            c.plate(&format!("sign.{i}"), rect, 13.0, if watched { Tone::Watched } else { Tone::Plate });
            if watched {
                // `inset 0 0 0 1px rgba(245,165,36,.22)` over the row's own #231E16.
                let ring = widgets::over(Tone::Amber, 0.22, Tone::Watched);
                c.panel(&format!("sign.{i}.ring"), "outline", PanelInstance::outline(rect, 13.0, 1.0, widgets::with_canvas_alpha(c, ring)), Some(ring));
            }
            for panel in self.mark(sign.mark, [x0 + 32.0, y + 23.0], IN_A_LINE) {
                c.panel(&format!("sign.{i}.mark"), "sign", panel, None);
            }
            c.icon_in(&format!("sign.{i}.icon"), sign.icon, [x0 + 48.0, y + 15.0, 16.0, 16.0], &NONE);
            let (color, left) = (Tone::Text.rgba(), x0 + 74.0);
            let mut runs = Vec::new();
            if let Some(app) = &sign.app {
                let room = 224.0 - c.measure(&format!(" {}", sign.text), text::ROW, 400, 0.0);
                let (app, _) = spatil_hud::text::fit(app, &c.font, text::ROW, 500, room);
                runs.push(Run::text(app.clone(), 500, color).id(format!("sign.{i}.app")).underline());
                if let Some(goes) = sign.goes {
                    self.card.hits.push(goes, [left, y + 14.5, c.measure(&app, text::ROW, 500, 0.0), 17.0]);
                    self.card.hits.round([left - 2.0, y + 13.5, c.measure(&app, text::ROW, 500, 0.0) + 4.0, 19.0], 6.0);
                }
            }
            let text = if runs.is_empty() { sign.text } else { format!(" {}", sign.text) };
            runs.push(Run::text(text, 400, color).id(format!("sign.{i}.text")));
            let line = if sign.more.is_some() { y + 6.0 } else { y + 14.5 };
            c.flow(&format!("sign.{i}.line"), &runs, left, line, 224.0, text::ROW, 17.0, Align::Left);
            if let Some(more) = &sign.more {
                let (more, _) = spatil_hud::text::fit(more, &c.font, text::ROW, 400, 224.0);
                c.text(&format!("sign.{i}.more"), &more, left, line + 17.0, text::ROW, 400, 0.0, color);
            }
            let Some(stops) = sign.stops else { continue };
            let w = c.measure("Stop", text::SMALL, 500, 0.0) + 24.0;
            let stop = [x0 + 358.0 - w, y + 6.0, w, 34.0];
            c.plate(&format!("sign.{i}.stop"), stop, corner::BUTTON, if watched { Tone::WatchedKey } else { Tone::Key });
            widgets::centred_text(c, &format!("sign.{i}.stop"), "Stop", stop, text::SMALL, 500, color);
            self.card.hits.push(stops, stop);
            self.card.hits.round(stop, corner::BUTTON);
        }
    }

    fn draw_tray(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let label = "RUNNING IN BACKGROUND";
        let label_w = c.text("tray.label", label, x0 + pad::CARD, top + 8.5, text::LABEL, 500, 0.6, Tone::Quiet.rgba());
        let room = ((width::PLATE - label_w - 12.0 + 12.0) / 44.0).floor().max(0.0) as usize;
        let shown: Vec<_> = data.tray.iter().take(room).collect();
        let n = shown.len() as f32;
        for (i, entry) in shown.into_iter().enumerate() {
            let x = x0 + 364.0 - (n - i as f32) * 32.0 - (n - 1.0 - i as f32) * 12.0;
            let rect = [x, top, 32.0, 32.0];
            let target = match &entry.module {
                Some(id) => Target::Tray(id.clone()),
                None => Target::Surface,
            };
            let hover = entry.module.is_some() && self.hovering(&target);
            widgets::button(c, &format!("tray.button.{i}"), rect, corner::BUTTON, Style::Icon(None), "", 0.0, 0, hover);
            c.pixmap(&format!("tray.icon.{i}"), &entry.key, [x + 7.0, top + 7.0, 18.0, 18.0]);
            if let Some(id) = entry.module.clone() {
                self.card.hits.push(target, rect);
                self.card.hits.round(rect, corner::BUTTON);
                self.module_slots.push((id, rect));
            }
        }
    }

    fn draw_destinations(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        for (i, target) in destinations(self.drawer.has_apps()).into_iter().enumerate() {
            let x = x0 + pad::CARD + 89.0 * i as f32;
            let rect = [x, top, 81.0, 60.0];
            let (name, label) = match target {
                Target::Destination(dest) => (dest.icon(), dest.label()),
                _ => ("apps", "Apps"),
            };
            let fill = widgets::fill(Tone::Plate, self.hovering(&target));
            c.plate(&format!("dest.{name}.plate"), rect, corner::PLATE, fill);
            c.icon(&format!("dest.{name}.icon"), name, x + 31.0, top + 10.0);
            let alerts = if target == Target::Destination(Destination::Alerts) { self.agent.alerts } else { 0 };
            let label = if alerts > 0 { format!("{alerts} new") } else { label.to_string() };
            if alerts > 0 {
                for panel in self.mark(Mark::Alerts { held: self.agent.focus }, [x + 50.0, top + 13.0], IN_A_LINE) {
                    c.panel(&format!("dest.{name}.mark"), "sign", panel, None);
                }
            }
            let w = c.measure(&label, text::DETAIL, 500, 0.0);
            c.text(&format!("dest.{name}.label"), &label, x + (81.0 - w) * 0.5, top + 35.0, text::DETAIL, 500, 0.0, Tone::Quiet.rgba());
            self.card.hits.push(target, rect);
            self.card.hits.round(rect, corner::PLATE);
        }
    }

    /// What every tile has: its plate, icon, title and detail, and a chevron if it leads somewhere.
    #[allow(clippy::too_many_arguments)]
    fn draw_tile(&mut self, c: &mut Canvas, [x, y]: [f32; 2], id: &str, on: bool, title: &str, detail: &str, leads: bool, target: &Target) {
        self.draw_tile_with(c, [x, y, TILE], id, Some((id, on)), title, detail, leads, target);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tile_with(&mut self, c: &mut Canvas, [x, y, width]: [f32; 3], id: &str, icon: Option<(&str, bool)>, title: &str, detail: &str, leads: bool, target: &Target) {
        c.plate(&format!("tile.{id}.plate"), [x, y, width, 58.0], corner::PLATE, widgets::fill(Tone::Plate, self.hovering(target)));
        if let Some((icon, on)) = icon {
            c.icon_with(&format!("tile.{id}.icon"), icon, x + 21.0, y + 21.0, &[(Tone::Text, if on { Tone::OnAccent } else { Tone::Text })]);
        }
        c.text(&format!("tile.{id}.title"), title, x + 58.0, y + 12.5, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        let room = width - if leads { 88.0 } else { 68.0 };
        let (detail, _) = spatil_hud::text::fit(detail, &c.font, text::DETAIL, 400, room);
        c.text(&format!("tile.{id}.detail"), &detail, x + 58.0, y + 30.5, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        if leads {
            c.icon(&format!("tile.{id}.chevron"), "chevron", x + width - 24.0, y + 22.0);
        }
    }

    fn draw_tiles(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let at = |col: f32, row: f32| (x0 + pad::CARD + 178.0 * col, top + 66.0 * row);
        let chip_color = |on: bool, hover: bool| widgets::fill(if on { Tone::Accent } else { Tone::Key }, hover);

        // Wi-Fi: the chip toggles the radio (not when hard-blocked), the text pushes the panel.
        let (x, y) = at(0.0, 0.0);
        if self.panel_source(Panel::Wifi) == Source::Absent {
            self.draw_absent_tile(c, "wifi", x, y, "Wi-Fi", Target::WifiText);
        } else {
            self.draw_tile(c, [x, y], "wifi", data.wifi_on, "Wi-Fi", &wifi_detail(data), true, &Target::WifiText);
            let ring_box = [x + 10.0, y + 10.0, 38.0, 38.0];
            let signal = data.current.as_ref().filter(|_| data.wifi_on).map_or(0.0, |n| n.strength as f32 / 100.0);
            widgets::ring(c, "tile.wifi.ring", ring_box, signal, Tone::Text.rgba());
            let chip_hover = !data.wifi_blocked && self.hovering(&Target::WifiChip);
            widgets::chip(c, "tile.wifi.chip", ring_box, chip_color(data.wifi_on, chip_hover));
            if !data.wifi_blocked {
                self.hit(c, "tile.wifi.chip.hit", Target::WifiChip, ring_box);
                self.card.hits.round(ring_box, 19.0);
            }
            self.hit(c, "tile.wifi.text.hit", Target::WifiText, [x + 48.0, y, 122.0, 58.0]);
            self.card.hits.round([x, y, TILE, 58.0], corner::PLATE);
        }

        // Bluetooth: the chip toggles the adapter (not when hard-blocked), the text pushes the panel.
        let (x, y) = at(1.0, 0.0);
        if self.panel_source(Panel::Bluetooth) == Source::Absent {
            self.draw_absent_tile(c, "bluetooth", x, y, "Bluetooth", Target::BluetoothText);
        } else {
            let on = data.bluetooth_on;
            let detail = match (&data.bluetooth_device, on) {
                (_, false) => "Off".to_string(),
                (Some(device), true) => device.clone(),
                (None, true) => "On".to_string(),
            };
            self.draw_tile(c, [x, y], "bluetooth", on, "Bluetooth", &detail, true, &Target::BluetoothText);
            let ring_box = [x + 10.0, y + 10.0, 38.0, 38.0];
            let chip_hover = !data.bluetooth_blocked && self.hovering(&Target::BluetoothChip);
            widgets::chip(c, "tile.bluetooth.chip", ring_box, chip_color(on, chip_hover));
            if !data.bluetooth_blocked {
                self.hit(c, "tile.bluetooth.chip.hit", Target::BluetoothChip, ring_box);
                self.card.hits.round(ring_box, 19.0);
            }
            self.hit(c, "tile.bluetooth.text.hit", Target::BluetoothText, [x + 48.0, y, 122.0, 58.0]);
            self.card.hits.round([x, y, TILE, 58.0], corner::PLATE);
        }

        // Battery, or without one the power mode; with neither, Focus has the row.
        let (x, y) = at(0.0, 1.0);
        let mut focus_place = [x + 178.0, y, TILE];
        if let Some(battery) = data.battery.as_ref() {
            self.draw_battery_tile(c, x, y, battery);
        } else if let Some((mode, name)) = self.power_mode_now() {
            self.draw_tile_with(c, [x, y, TILE], "power-mode", None, "Power mode", name, true, &Target::Battery);
            let icon = mode.unwrap_or(PowerMode::Balanced).icon();
            c.icon_with("tile.power-mode.icon", icon, x + 20.5, y + 20.5, &[(Tone::Bare, Tone::Text)]);
            widgets::chip(c, "tile.power-mode.chip", [x + 10.0, y + 10.0, 38.0, 38.0], Tone::Key);
            self.card.hits.push(Target::Battery, [x, y, TILE, 58.0]);
            self.card.hits.round([x, y, TILE, 58.0], corner::PLATE);
        } else {
            focus_place = [x, y, 178.0 + TILE];
        }

        // Focus: the whole tile toggles the orb's hollow ring.
        let [x, y, width] = focus_place;
        let focus = self.agent.focus;
        self.draw_tile_with(c, focus_place, "focus", Some(("focus", false)), "Focus", if focus { "On" } else { "Off" }, false, &Target::Focus);
        let ring_box = [x + 10.0, y + 10.0, 38.0, 38.0];
        widgets::chip(c, "tile.focus.chip", ring_box, chip_color(focus, false));
        self.card.hits.push(Target::Focus, [x, y, width, 58.0]);
        self.card.hits.round([x, y, width, 58.0], corner::PLATE);
    }

    /// A tile whose service is absent: "Unavailable" on a `#2B3037` chip with no ring; the chip
    /// takes no clicks, the text area still pushes `text`'s panel.
    fn draw_absent_tile(&mut self, c: &mut Canvas, id: &str, x: f32, y: f32, title: &str, text: Target) {
        self.draw_tile(c, [x, y], id, false, title, "Unavailable", true, &text);
        widgets::chip(c, &format!("tile.{id}.chip"), [x + 10.0, y + 10.0, 38.0, 38.0], Tone::Key);
        self.hit(c, &format!("tile.{id}.text.hit"), text, [x + 48.0, y, 122.0, 58.0]);
        self.card.hits.round([x, y, TILE, 58.0], corner::PLATE);
    }

    fn draw_battery_tile(&mut self, c: &mut Canvas, x: f32, y: f32, battery: &crate::control::Battery) {
        let ring_box = [x + 10.0, y + 10.0, 38.0, 38.0];
        let (level, detail) = (battery.percent as f32 / 100.0, battery_detail(battery));
        self.draw_tile(c, [x, y], "battery", false, "Battery", &detail, true, &Target::Battery);
        let arc = self.low_battery().map_or(Tone::Text.rgba(), |low| self.low_color(low));
        widgets::ring(c, "tile.battery.ring", ring_box, level, arc);
        widgets::chip(c, "tile.battery.chip", ring_box, Tone::Key);
        self.card.hits.push(Target::Battery, [x, y, TILE, 58.0]);
        self.card.hits.round([x, y, TILE, 58.0], corner::PLATE);
    }

    fn draw_toggles(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        let world = self.world;
        let toggles = [
            (Toggle::NightLight, "night", "night-light", "Night light", self.card.night_light),
            (Toggle::KeepAwake, "awake", "keep-awake", "Keep awake", self.card.keep_awake),
            (Toggle::World, "world", "world-grid", world, false),
            (Toggle::Capture, "capture", "capture", "Capture", false),
        ];
        for (i, (toggle, id, icon, label, on)) in toggles.into_iter().enumerate() {
            let x = x0 + pad::CARD + 89.0 * i as f32;
            let target = Target::Toggle(toggle);
            let circle = [x + 18.5, top, 44.0, 44.0];
            let fill = widgets::fill(if on { Tone::Accent } else { Tone::Round }, self.hovering(&target));
            c.plate(&format!("toggle.{id}.circle"), circle, 22.0, fill);
            if toggle == Toggle::World {
                // The projected plane fills the circle's box; its drawn extent is what Chrome measures.
                c.icon("toggle.world.glyph", icon, circle[0], circle[1]);
                c.hit("toggle.world.icon", [circle[0] + 10.945, circle[1] + 18.34, 22.11, 8.1]);
            } else {
                c.icon_with(&format!("toggle.{id}.icon"), icon, circle[0] + 13.0, circle[1] + 13.0, &[(Tone::Text, if on { Tone::OnAccent } else { Tone::Text })]);
            }
            let color = paint(if on { Tone::Text } else { Tone::Quiet });
            let w = c.measure(label, text::LABEL, 400, 0.0);
            c.text(&format!("toggle.{id}.label"), label, x + (81.0 - w) * 0.5, top + 50.0, text::LABEL, 400, 0.0, color);
            self.hit(c, &format!("toggle.{id}.hit"), target, [x, top, 81.0, 65.0]);
            self.card.hits.round(circle, 22.0);
        }
    }

    fn draw_sliders(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let row = top + 2.0;
        self.draw_speaker(c, "slider.volume.icon", x0, row, data);
        let track = [x0 + 50.0, row + 14.0, 224.0, 6.0];
        let slider = if data.muted { widgets::slider_off } else { widgets::slider };
        slider(c, "slider.volume", track, data.volume);
        self.card.hits.push(Target::Slider(Slider::Volume), [track[0] - 8.0, row, track[2] + 16.0, 34.0]);
        self.card.hits.round(crate::panels::slider_ring(track), 10.0);
        self.draw_slider_link(c, ("slider.volume.output", "slider.volume.chevron"), x0, row, &data.output, Target::Output);

        if let Some(brightness) = data.brightness {
            let row = top + 40.0;
            c.icon("slider.brightness.icon", "brightness", x0 + 20.0, row + 8.0);
            let track = [x0 + 50.0, row + 14.0, 224.0, 6.0];
            widgets::slider(c, "slider.brightness", track, brightness);
            self.card.hits.push(Target::Slider(Slider::Brightness), [track[0] - 8.0, row, track[2] + 16.0, 34.0]);
            self.card.hits.round(crate::panels::slider_ring(track), 10.0);
            let ids = ("slider.brightness.link", "slider.brightness.chevron");
            self.draw_slider_link(c, ids, x0, row, &data.display, Target::Display);
        }
    }

    /// The speaker left of a volume slider, whose row begins at `row`. Without a sound system it is only a picture.
    pub(crate) fn draw_speaker(&mut self, c: &mut Canvas, id: &str, x0: f32, row: f32, data: &ControlData) {
        let icon = crate::level::speaker(data.volume, data.muted);
        let target = (self.panel_source(Panel::Sound) != Source::Absent).then_some(Target::Speaker);
        self.icon_button(c, id, icon, [x0 + 20.0, row + 8.0], target, [x0 + 8.0, row, 34.0, 34.0]);
    }

    /// An 18 px icon that is pressed: a round plate under it while the pointer is there.
    pub(crate) fn icon_button(&mut self, c: &mut Canvas, id: &str, icon: &str, [x, y]: [f32; 2], target: Option<Target>, hit: [f32; 4]) {
        if let Some(target) = target {
            if self.hovering(&target) {
                c.plate(&format!("{id}.plate"), [x - 4.0, y - 4.0, 26.0, 26.0], 13.0, Tone::Key);
            }
            self.card.hits.push(target, hit);
            self.card.hits.round([x - 5.0, y - 5.0, 28.0, 28.0], corner::BUTTON);
            c.edge([x - 5.0, y - 5.0, 28.0, 28.0], corner::BUTTON, Edge::Plain);
        }
        c.icon(id, icon, x, y);
    }

    /// A slider row's "<label> ›" link: 74 wide, right-aligned at the row's end.
    fn draw_slider_link(&mut self, c: &mut Canvas, ids: (&str, &str), x0: f32, row: f32, label: &str, target: Target) {
        let link = [x0 + 286.0, row + 9.5, 74.0, 15.0];
        let chevron_x = link[0] + link[2] - 13.0;
        // A live sink's name can be longer than the 74px link; it must not run over the track.
        let (label, _) = spatil_hud::text::fit(label, &c.font, text::DETAIL, 400, chevron_x - 2.0 - link[0]);
        let text_x = chevron_x - 2.0 - c.measure(&label, text::DETAIL, 400, 0.0);
        let color = widgets::fill(Tone::Quiet, self.hovering(&target)).rgba();
        c.text(ids.0, &label, text_x, link[1], text::DETAIL, 400, 0.0, color);
        c.icon(ids.1, "chevron-small", chevron_x, row + 10.5);
        let round = [text_x - 7.0, link[1] - 6.0, link[0] + link[2] - text_x + 11.0, 27.0];
        c.edge(round, 8.0, Edge::Plain);
        self.card.hits.push(target, link);
        self.card.hits.round(round, 8.0);
    }

    /// The Foot: time and date beside the orb, with Settings and Power when `actions`.
    pub fn draw_foot(&mut self, c: &mut Canvas, x0: f32, top: f32, corner: Corner, date: &str, actions: bool) {
        // Under the voice flow the transcript takes the Foot's place (`draw_voice_foot`).
        if self.voice_in_card() {
            return;
        }
        let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
        let secs = self.frame.as_ref().map_or(0, |f| f.seconds_of_day as u32);
        let time = format!("{:02}:{:02}", (secs / 3600) % 24, (secs / 60) % 60);
        // Mirrored on left corners: orb, buttons, and the time at the card's other edge.
        let buttons_x = if left { x0 + 80.0 } else { x0 + 222.0 };
        let leads = actions && self.drawer.has_apps();
        let (time_w, date_w) = (c.measure(&time, 28.0, 300, 0.5) - 0.5, c.measure(date, text::ROW, 400, 0.0));
        // In line with the arrows of the sliders' links above it.
        let chevron_x = if left { x0 + 347.0 } else { x0 + pad::CARD + date_w + 3.0 };
        let (time_x, date_x) = match (left, leads) {
            (false, _) => (x0 + pad::CARD, x0 + pad::CARD),
            (true, true) => (x0 + 360.0 - time_w, chevron_x - 3.0 - date_w),
            (true, false) => (x0 + 360.0 - time_w, x0 + 360.0 - date_w),
        };
        // A drawn-out strip (the crown's, or Level's) lies over the foot while it is out;
        // the buttons draw above the orb shader's strip, so they step back with the time.
        let covered = self.foot_covered();
        let saved = c.alpha;
        c.alpha *= 1.0 - covered;
        c.text("foot.time", &time, time_x, top - 0.19, 28.0, 300, 0.5, Tone::Text.rgba());
        let lit = self.hovering(&Target::Date) || self.hovering(&Target::Destination(Destination::Calendar));
        let color = widgets::fill(Tone::Quiet, leads && lit).rgba();
        c.text("foot.date", date, date_x, top + 35.17, text::ROW, 400, 0.0, color);
        if leads {
            c.icon("foot.date.chevron", "chevron-small", chevron_x, top + 37.17);
            if covered < 0.5 {
                let round = [date_x - 7.0, top + 33.0, chevron_x + 20.0 - date_x, 22.0];
                c.edge(round, 8.0, Edge::Plain);
                self.card.hits.push(Target::Date, [date_x, top, chevron_x + 13.0 - date_x, 56.0]);
                self.card.hits.round(round, 8.0);
            }
        }
        if !actions {
            c.alpha = saved;
            return;
        }
        for (place, id, icon, target) in [(0.0, "foot.settings", "settings", Target::Settings), (1.0, "foot.power", "power", Target::Power)] {
            let rect = [buttons_x + 42.0 * place, top + 10.0, 36.0, 36.0];
            let hover = self.hovering(&target);
            widgets::button(c, id, rect, corner::PLAN_BUTTON, Style::Icon(Some(Tone::Plate)), "", 0.0, 0, hover);
            c.icon(&format!("{id}.icon"), icon, rect[0] + 9.5, rect[1] + 9.5);
            if covered < 0.5 {
                self.card.hits.push(target, rect);
                self.card.hits.round(rect, corner::PLAN_BUTTON);
            }
        }
        c.alpha = saved;
    }

    /// What each Overview target does.
    pub fn card_activate(&mut self, target: Target) {
        match target {
            Target::Destination(dest) => self.card_push(match dest {
                Destination::Alerts => Panel::Alerts,
                Destination::Calendar => Panel::Calendar,
                Destination::Windows => Panel::Windows,
                Destination::Map => Panel::Map,
            }),
            Target::Date => self.card_push(Panel::Calendar),
            Target::BluetoothText => self.card_push(Panel::Bluetooth),
            Target::Battery => self.card_push(Panel::Battery),
            Target::Output => self.card_push(Panel::Sound),
            Target::Display => self.card_push(Panel::Displays),
            Target::Settings => self.ask(Request::Settings),
            Target::Apps => self.ask(Request::AppDrawer),
            Target::Power => self.card_push(Panel::Session),
            Target::Toggle(Toggle::Capture) => self.card_push(Panel::Capture),
            Target::Toggle(Toggle::NightLight) => self.ask(Request::NightLight(!self.card.night_light)),
            Target::Toggle(Toggle::KeepAwake) => self.ask(Request::KeepAwake(!self.card.keep_awake)),
            Target::PrivacyStop(i) => self.privacy_stop(i),
            Target::PrivacyApp(i) => self.privacy_fly(i),
            Target::RecordingStop => self.ask(Request::StopRecording),
            Target::TimerStop => self.pick_timer(crate::timer::TimerRow::Stop),
            Target::Toggle(Toggle::World) => self.ask(Request::ToggleScene),
            Target::Focus => self.agent.focus = !self.agent.focus,
            Target::Speaker => self.set_muted(!self.control.muted),
            Target::WifiChip => self.set_wireless_enabled(!self.control_data().wifi_on),
            Target::BluetoothChip => self.set_bluetooth_powered(!self.control_data().bluetooth_on),
            other => self.wifi_activate(other),
        }
    }

    /// Who is using the microphone, camera or screen: the sample's rows while they are asked for.
    pub fn privacy_shown(&self) -> &[PrivacyRow] {
        if self.agent.privacy { &self.demo.privacy } else { &self.system.privacy }
    }

    pub(crate) fn privacy_report(&self) -> Vec<serde_json::Value> {
        let line = |(i, row): (usize, &PrivacyRow)| {
            serde_json::json!({
                "app": row.app, "does": row.does, "says": crate::signs::does(row),
                "at": self.card.hits.rect_of(|t| *t == Target::PrivacyApp(i)),
                "stop": self.card.hits.rect_of(|t| *t == Target::PrivacyStop(i)),
            })
        };
        self.privacy_shown().iter().enumerate().map(line).collect()
    }

    fn privacy_stop(&mut self, i: usize) {
        if !self.agent.privacy {
            self.ask(Request::PrivacyStop(i));
        } else if i < self.demo.privacy.len() && self.demo.stop_privacy(i) {
            self.agent.privacy = false;
        }
    }

    fn privacy_fly(&mut self, i: usize) {
        if !self.agent.privacy {
            self.ask(Request::PrivacyFly(i));
        } else if let Some(row) = self.demo.privacy.get(i) {
            crate::sample::log(&format!("fly to {}", row.app));
        }
    }

    pub fn set_wireless_enabled(&mut self, on: bool) {
        if self.sampled {
            self.control.wifi_on = on;
        } else if !self.control.wifi_blocked {
            self.ask(Request::Wifi(crate::system::WifiRequest::Power(on)));
        }
    }

    pub fn set_bluetooth_powered(&mut self, on: bool) {
        if self.sampled {
            self.control.bluetooth_on = on;
        } else if !self.control.bluetooth_blocked {
            self.ask(Request::BluetoothPower(on));
        }
    }

    pub fn set_muted(&mut self, on: bool) {
        if self.control.muted == on {
            return;
        }
        if self.sampled {
            self.control.muted = on;
        } else {
            self.ask(Request::Muted(on));
        }
    }

    pub fn set_mic_muted(&mut self, on: bool) {
        if !self.sampled {
            return self.ask(Request::MicMuted(on));
        }
        self.control.mic_muted = on;
        for row in self.demo.privacy.iter_mut().filter(|row| row.icon == "privacy-mic") {
            row.silenced = on;
        }
    }

    /// Turning it up is heard, even if it was muted.
    pub fn turn_volume(&mut self, by: f32) {
        if by > 0.0 {
            self.set_muted(false);
        }
        self.set_slider(Slider::Volume, self.control.volume + by);
    }

    pub fn set_slider(&mut self, slider: Slider, value: f32) {
        let value = value.clamp(0.0, 1.0);
        match (self.sampled, slider) {
            (true, Slider::Volume) => self.control.volume = value,
            (true, Slider::Brightness) => self.control.brightness = Some(value),
            (true, Slider::App(i)) => {
                if let Some(app) = self.demo.apps.get_mut(i) {
                    app.volume = value;
                }
            }
            (false, Slider::Volume) => self.ask(Request::Volume(value)),
            (false, Slider::Brightness) => self.ask(Request::Brightness(value)),
            (false, Slider::App(i)) => self.ask(Request::AppVolume(i, value)),
            (_, Slider::Display) => self.set_display_brightness(value),
        }
    }

    /// An app row's volume: the live app's, or the demo's.
    fn sound_app_volume(&self, i: usize) -> f32 {
        match self.panel_source(Panel::Sound) {
            Source::Live => self.system.sound.apps.get(i).map_or(0.0, |a| a.1),
            _ => self.demo.apps.get(i).map_or(0.0, |a| a.volume),
        }
    }

    fn slider_track(&self, slider: Slider) -> Option<[f32; 4]> {
        let hit = self.card_target_rect(&Target::Slider(slider))?;
        let knob = if matches!(slider, Slider::App(_)) { 6.0 } else { 8.0 };
        Some([hit[0] + knob, hit[1], hit[2] - knob * 2.0, hit[3]])
    }

    /// A press on the handle moves it a little, which turns nothing up yet.
    pub(crate) fn slider_grab(&mut self, slider: Slider, point: crate::geom::Point) {
        let Some(track) = self.slider_track(slider).filter(|_| slider == Slider::Volume) else { return };
        let volume = self.control.volume;
        let knob = widgets::slider_knob(track, volume);
        let on_handle = (knob[0]..=knob[0] + knob[2]).contains(&(point.x as f32));
        self.card.drag_low = if on_handle { widgets::slider_value_at(track, point.x as f32) } else { volume };
    }

    pub fn slider_drag(&mut self, slider: Slider, point: crate::geom::Point) {
        let Some(track) = self.slider_track(slider) else { return };
        let value = widgets::slider_value_at(track, point.x as f32);
        if slider == Slider::Volume {
            if value > self.card.drag_low + TURNED_UP {
                self.set_muted(false);
            }
            self.card.drag_low = self.card.drag_low.min(value);
        }
        self.set_slider(slider, value);
    }

    pub fn slider_scroll(&mut self, slider: Slider, notches: f32) {
        let data = self.control_data();
        let value = match slider {
            Slider::Volume => return self.turn_volume(widgets::SLIDER_STEP * notches),
            Slider::Brightness => data.brightness.unwrap_or(0.0),
            Slider::App(i) => self.sound_app_volume(i),
            Slider::Display => self.display_brightness(),
        };
        self.set_slider(slider, widgets::slider_scroll(value, notches));
    }
}

#[cfg(test)]
#[path = "tests/overview.rs"]
mod tests;
