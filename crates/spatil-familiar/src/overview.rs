//! The control centre's Overview panel.

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::widgets::{self, Style, hex};

use crate::card::{Destination, Panel, Slider, Target, Toggle};
use crate::control::ControlData;
use crate::sample::Source;
use crate::Familiar;
use crate::sample::PrivacyRow;
use crate::system::Request;

const GAP: f32 = 14.0;
const PAD_FAR: f32 = 16.0;
const PAD_NEAR: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// Who is using the microphone, camera or screen, while it is on.
    Privacy,
    Tray,
    Destinations,
    Tiles,
    Toggles,
    Sliders,
    Foot,
}

/// Far edge to orb, with each section's height; the tray and brightness drop out when absent,
/// and `privacy` rows (46 tall, 6 apart) come above everything while privacy is on.
pub fn sections(data: &ControlData, privacy: usize) -> Vec<(Section, f32)> {
    let mut out = Vec::new();
    if privacy > 0 {
        out.push((Section::Privacy, 46.0 * privacy as f32 + 6.0 * (privacy - 1) as f32));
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

pub fn height(data: &ControlData, privacy: usize) -> f32 {
    let s = sections(data, privacy);
    PAD_FAR + s.iter().map(|(_, h)| h).sum::<f32>() + GAP * (s.len() as f32 - 1.0) + PAD_NEAR
}

/// Each section's top: stacked from the far edge for bottom corners, from the orb for top ones.
pub fn tops(corner: Corner, card: [f32; 4], data: &ControlData, privacy: usize) -> Vec<(Section, f32)> {
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let mut s = sections(data, privacy);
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

impl Familiar {
    fn hit(&mut self, c: &mut Canvas, id: &str, target: Target, rect: [f32; 4]) {
        self.hit_area(c, id, target, rect);
    }

    pub fn draw_overview(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, data: &ControlData) {
        let x0 = card[0];
        let privacy = self.privacy_shown().len();
        for (section, top) in tops(corner, card, data, privacy) {
            match section {
                Section::Privacy => self.draw_privacy(c, x0, top),
                Section::Tray => self.draw_tray(c, x0, top, data),
                Section::Destinations => self.draw_destinations(c, x0, top),
                Section::Tiles => self.draw_tiles(c, x0, top, data),
                Section::Toggles => self.draw_toggles(c, x0, top),
                Section::Sliders => self.draw_sliders(c, x0, top, data),
                Section::Foot => self.draw_foot(c, x0, top, corner, &data.date, true),
            }
        }
    }

    fn draw_privacy(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        use spatil_hud::canvas::{Align, Run};
        use spatil_hud::render::panel::PanelInstance;
        for (i, row) in self.privacy_shown().to_vec().into_iter().enumerate() {
            let y = top + 52.0 * i as f32;
            let rect = [x0 + 16.0, y, 348.0, 46.0];
            c.plate(&format!("privacy.{i}"), rect, 13.0, hex("#231E16"));
            // `inset 0 0 0 1px rgba(245,165,36,.22)` over the row's own #231E16.
            let ring = widgets::over("#F5A524", 0.22, "#231E16");
            c.panel(&format!("privacy.{i}.ring"), "outline", PanelInstance::outline(rect, 13.0, 1.0, widgets::with_canvas_alpha(c, ring)), Some(ring));
            c.plate(&format!("privacy.{i}.dot"), [x0 + 28.0, y + 19.0, 8.0, 8.0], 4.0, hex("#F5A524"));
            c.icon(&format!("privacy.{i}.icon"), row.icon, x0 + 46.0, y + 15.0);
            let runs = [
                Run::text(format!("{} · ", row.what), 400, hex("#F2F4F8")).id(format!("privacy.{i}.what")),
                Run::text(row.app.clone(), 500, hex("#F2F4F8")).id(format!("privacy.{i}.app")).underline(),
            ];
            let what_w = c.measure(&format!("{} · ", row.what), 12.5, 400, 0.0);
            let app_w = c.measure(&row.app, 12.5, 500, 0.0);
            c.flow(&format!("privacy.{i}.what"), &runs, x0 + 72.0, y + 14.5, 226.0, 12.5, 17.0, Align::Left);
            self.card.hits.push(Target::PrivacyApp(i), [x0 + 72.0 + what_w, y + 14.5, app_w, 17.0]);
            if !row.stoppable {
                continue;
            }
            let w = c.measure("Stop", 12.0, 500, 0.0) + 24.0;
            let stop = [x0 + 358.0 - w, y + 6.0, w, 34.0];
            c.plate(&format!("privacy.{i}.stop"), stop, 9.0, hex("#3A3120"));
            widgets::centred_text(c, &format!("privacy.{i}.stop"), "Stop", stop, 12.0, 500, hex("#F2F4F8"));
            self.card.hits.push(Target::PrivacyStop(i), stop);
        }
    }

    fn draw_tray(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let label = "RUNNING IN BACKGROUND";
        let label_w = c.text("tray.label", label, x0 + 16.0, top + 8.5, 11.0, 500, 0.6, hex("#9AA3AF"));
        let room = ((348.0 - label_w - 12.0 + 12.0) / 44.0).floor().max(0.0) as usize;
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
            widgets::button(c, &format!("tray.button.{i}"), rect, 9.0, Style::Icon(None), "", 0.0, 0, hover);
            c.pixmap(&format!("tray.icon.{i}"), &entry.key, [x + 7.0, top + 7.0, 18.0, 18.0]);
            if let Some(id) = entry.module.clone() {
                self.card.hits.push(target, rect);
                self.module_slots.push((id, rect));
            }
        }
    }

    fn draw_destinations(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        for (i, target) in destinations(self.drawer.has_apps()).into_iter().enumerate() {
            let x = x0 + 16.0 + 89.0 * i as f32;
            let rect = [x, top, 81.0, 60.0];
            let (name, label) = match target {
                Target::Destination(dest) => (dest.icon(), dest.label()),
                _ => ("apps", "Apps"),
            };
            let fill = widgets::fill("#1D2128", self.hovering(&target));
            c.plate(&format!("dest.{name}.plate"), rect, 14.0, fill);
            c.icon(&format!("dest.{name}.icon"), name, x + 31.0, top + 10.0);
            let w = c.measure(label, 11.5, 500, 0.0);
            c.text(&format!("dest.{name}.label"), label, x + (81.0 - w) * 0.5, top + 35.0, 11.5, 500, 0.0, hex("#9AA3AF"));
            self.card.hits.push(target, rect);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tile_text(&self, c: &mut Canvas, id: &str, x: f32, y: f32, title: &str, detail: &str, width: f32) {
        c.text(&format!("tile.{id}.title"), title, x + 58.0, y + 12.5, 13.0, 500, 0.0, hex("#F2F4F8"));
        let (detail, _) = spatil_hud::text::fit(detail, &c.font, 11.5, 400, width);
        c.text(&format!("tile.{id}.detail"), &detail, x + 58.0, y + 30.5, 11.5, 400, 0.0, hex("#9AA3AF"));
    }

    fn draw_tiles(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let at = |col: f32, row: f32| (x0 + 16.0 + 178.0 * col, top + 66.0 * row);
        let chip_color = |on: bool, hover: bool| widgets::fill(if on { "#4A90E2" } else { "#2B3037" }, hover);

        // Wi-Fi: the chip toggles the radio (not when hard-blocked), the text pushes the panel.
        let (x, y) = at(0.0, 0.0);
        if self.panel_source(Panel::Wifi) == Source::Absent {
            self.draw_absent_tile(c, "wifi", x, y, "Wi-Fi", "wifi", Target::WifiText);
        } else {
            let text_hover = self.hovering(&Target::WifiText);
            c.plate("tile.wifi.plate", [x, y, 170.0, 58.0], 14.0, widgets::fill("#1D2128", text_hover));
            let ring_box = [x + 10.0, y + 10.0, 38.0, 38.0];
            let signal = data.current.as_ref().filter(|_| data.wifi_on).map_or(0.0, |n| n.strength as f32 / 100.0);
            widgets::ring(c, "tile.wifi.ring", ring_box, signal, hex("#F2F4F8"));
            let chip_hover = !data.wifi_blocked && self.hovering(&Target::WifiChip);
            widgets::chip(c, "tile.wifi.chip", ring_box, chip_color(data.wifi_on, chip_hover));
            c.icon("tile.wifi.icon", "wifi", x + 21.0, y + 21.0);
            self.tile_text(c, "wifi", x, y, "Wi-Fi", &wifi_detail(data), 82.0);
            c.icon("tile.wifi.chevron", "chevron", x + 146.0, y + 22.0);
            if !data.wifi_blocked {
                self.hit(c, "tile.wifi.chip.hit", Target::WifiChip, ring_box);
            }
            self.hit(c, "tile.wifi.text.hit", Target::WifiText, [x + 48.0, y, 122.0, 58.0]);
        }

        // Bluetooth: the chip toggles the adapter (not when hard-blocked), the text pushes the panel.
        let (x, y) = at(1.0, 0.0);
        if self.panel_source(Panel::Bluetooth) == Source::Absent {
            self.draw_absent_tile(c, "bluetooth", x, y, "Bluetooth", "bluetooth", Target::BluetoothText);
        } else {
            let text_hover = self.hovering(&Target::BluetoothText);
            c.plate("tile.bluetooth.plate", [x, y, 170.0, 58.0], 14.0, widgets::fill("#1D2128", text_hover));
            let ring_box = [x + 10.0, y + 10.0, 38.0, 38.0];
            let on = data.bluetooth_on;
            let chip_hover = !data.bluetooth_blocked && self.hovering(&Target::BluetoothChip);
            widgets::chip(c, "tile.bluetooth.chip", ring_box, chip_color(on, chip_hover));
            c.icon("tile.bluetooth.icon", "bluetooth", x + 21.0, y + 21.0);
            let detail = match (&data.bluetooth_device, on) {
                (_, false) => "Off".to_string(),
                (Some(device), true) => device.clone(),
                (None, true) => "On".to_string(),
            };
            self.tile_text(c, "bluetooth", x, y, "Bluetooth", &detail, 82.0);
            c.icon("tile.bluetooth.chevron", "chevron", x + 146.0, y + 22.0);
            if !data.bluetooth_blocked {
                self.hit(c, "tile.bluetooth.chip.hit", Target::BluetoothChip, ring_box);
            }
            self.hit(c, "tile.bluetooth.text.hit", Target::BluetoothText, [x + 48.0, y, 122.0, 58.0]);
        }

        // Battery: a reading; the whole tile is not built yet. No battery, no tile.
        let (x, y) = at(0.0, 1.0);
        if let Some(battery) = data.battery.as_ref() {
            self.draw_battery_tile(c, x, y, battery);
        }

        // Focus: the whole tile toggles the orb's hollow ring.
        let (x, y) = at(1.0, 1.0);
        let hover = self.hovering(&Target::Focus);
        c.plate("tile.focus.plate", [x, y, 170.0, 58.0], 14.0, widgets::fill("#1D2128", hover));
        let ring_box = [x + 10.0, y + 10.0, 38.0, 38.0];
        let focus = self.agent.focus;
        widgets::chip(c, "tile.focus.chip", ring_box, chip_color(focus, false));
        c.icon("tile.focus.icon", "focus", x + 21.0, y + 21.0);
        self.tile_text(c, "focus", x, y, "Focus", if focus { "On" } else { "Off" }, 102.0);
        self.card.hits.push(Target::Focus, [x, y, 170.0, 58.0]);
    }

    /// A tile whose service is absent: "Unavailable" on a `#2B3037` chip with no ring; the chip
    /// takes no clicks, the text area still pushes `text`'s panel.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_absent_tile(&mut self, c: &mut Canvas, id: &str, x: f32, y: f32, title: &str, icon: &str, text: Target) {
        let hover = self.hovering(&text);
        c.plate(&format!("tile.{id}.plate"), [x, y, 170.0, 58.0], 14.0, widgets::fill("#1D2128", hover));
        widgets::chip(c, &format!("tile.{id}.chip"), [x + 10.0, y + 10.0, 38.0, 38.0], hex("#2B3037"));
        c.icon(&format!("tile.{id}.icon"), icon, x + 21.0, y + 21.0);
        self.tile_text(c, id, x, y, title, "Unavailable", 82.0);
        c.icon(&format!("tile.{id}.chevron"), "chevron", x + 146.0, y + 22.0);
        self.hit(c, &format!("tile.{id}.text.hit"), text, [x + 48.0, y, 122.0, 58.0]);
    }

    fn draw_battery_tile(&mut self, c: &mut Canvas, x: f32, y: f32, battery: &crate::control::Battery) {
        let hover = self.hovering(&Target::Battery);
        c.plate("tile.battery.plate", [x, y, 170.0, 58.0], 14.0, widgets::fill("#1D2128", hover));
        let ring_box = [x + 10.0, y + 10.0, 38.0, 38.0];
        let (level, detail) = (battery.percent as f32 / 100.0, battery_detail(battery));
        let arc = if level <= 0.10 { hex("#F5A524") } else { hex("#F2F4F8") };
        widgets::ring(c, "tile.battery.ring", ring_box, level, arc);
        widgets::chip(c, "tile.battery.chip", ring_box, hex("#2B3037"));
        c.icon("tile.battery.icon", "battery", x + 21.0, y + 21.0);
        self.tile_text(c, "battery", x, y, "Battery", &detail, 78.0);
        c.icon("tile.battery.chevron", "chevron", x + 146.0, y + 22.0);
        self.card.hits.push(Target::Battery, [x, y, 170.0, 58.0]);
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
            let x = x0 + 16.0 + 89.0 * i as f32;
            let target = Target::Toggle(toggle);
            let circle = [x + 18.5, top, 44.0, 44.0];
            let fill = widgets::fill(if on { "#4A90E2" } else { "#262B33" }, self.hovering(&target));
            c.plate(&format!("toggle.{id}.circle"), circle, 22.0, fill);
            if toggle == Toggle::World {
                // The projected plane fills the circle's box; its drawn extent is what Chrome measures.
                c.icon("toggle.world.glyph", icon, circle[0], circle[1]);
                c.hit("toggle.world.icon", [circle[0] + 10.945, circle[1] + 18.34, 22.11, 8.1]);
            } else {
                c.icon(&format!("toggle.{id}.icon"), icon, circle[0] + 13.0, circle[1] + 13.0);
            }
            let color = hex(if on { "#F2F4F8" } else { "#9AA3AF" });
            let w = c.measure(label, 11.0, 400, 0.0);
            c.text(&format!("toggle.{id}.label"), label, x + (81.0 - w) * 0.5, top + 50.0, 11.0, 400, 0.0, color);
            self.hit(c, &format!("toggle.{id}.hit"), target, [x, top, 81.0, 65.0]);
        }
    }

    fn draw_sliders(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let row = top + 2.0;
        c.icon("slider.volume.icon", "volume", x0 + 20.0, row + 8.0);
        let track = [x0 + 50.0, row + 14.0, 224.0, 6.0];
        widgets::slider(c, "slider.volume", track, data.volume);
        self.card.hits.push(Target::Slider(Slider::Volume), [track[0] - 8.0, row, track[2] + 16.0, 34.0]);
        self.draw_slider_link(c, ("slider.volume.output", "slider.volume.chevron"), x0, row, &data.output, Target::Output);

        if let Some(brightness) = data.brightness {
            let row = top + 40.0;
            c.icon("slider.brightness.icon", "brightness", x0 + 20.0, row + 8.0);
            let track = [x0 + 50.0, row + 14.0, 224.0, 6.0];
            widgets::slider(c, "slider.brightness", track, brightness);
            self.card.hits.push(Target::Slider(Slider::Brightness), [track[0] - 8.0, row, track[2] + 16.0, 34.0]);
            let ids = ("slider.brightness.link", "slider.brightness.chevron");
            self.draw_slider_link(c, ids, x0, row, &data.display, Target::Display);
        }
    }

    /// A slider row's "<label> ›" link: 74 wide, right-aligned at the row's end.
    fn draw_slider_link(&mut self, c: &mut Canvas, ids: (&str, &str), x0: f32, row: f32, label: &str, target: Target) {
        let link = [x0 + 286.0, row + 9.5, 74.0, 15.0];
        let chevron_x = link[0] + link[2] - 13.0;
        // A live sink's name can be longer than the 74px link; it must not run over the track.
        let (label, _) = spatil_hud::text::fit(label, &c.font, 11.5, 400, chevron_x - 2.0 - link[0]);
        let text_x = chevron_x - 2.0 - c.measure(&label, 11.5, 400, 0.0);
        let color = widgets::fill("#9AA3AF", self.hovering(&target));
        c.text(ids.0, &label, text_x, link[1], 11.5, 400, 0.0, color);
        c.icon(ids.1, "chevron-small", chevron_x, row + 10.5);
        self.card.hits.push(target, link);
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
        let (time_w, date_w) = (c.measure(&time, 28.0, 300, 0.5) - 0.5, c.measure(date, 12.5, 400, 0.0));
        // In line with the arrows of the sliders' links above it.
        let chevron_x = if left { x0 + 347.0 } else { x0 + 16.0 + date_w + 3.0 };
        let (time_x, date_x) = match (left, leads) {
            (false, _) => (x0 + 16.0, x0 + 16.0),
            (true, true) => (x0 + 360.0 - time_w, chevron_x - 3.0 - date_w),
            (true, false) => (x0 + 360.0 - time_w, x0 + 360.0 - date_w),
        };
        // A drawn-out strip (the crown's, or Level's) lies over the foot while it is out;
        // the buttons draw above the orb shader's strip, so they step back with the time.
        let covered = self.foot_covered();
        let saved = c.alpha;
        c.alpha *= 1.0 - covered;
        c.text("foot.time", &time, time_x, top - 0.19, 28.0, 300, 0.5, hex("#F2F4F8"));
        let calendar = Target::Destination(Destination::Calendar);
        let color = widgets::fill("#9AA3AF", leads && self.hovering(&calendar));
        c.text("foot.date", date, date_x, top + 35.17, 12.5, 400, 0.0, color);
        if leads {
            c.icon("foot.date.chevron", "chevron-small", chevron_x, top + 37.17);
            if covered < 0.5 {
                self.card.hits.push(calendar, [date_x, top, chevron_x + 13.0 - date_x, 56.0]);
            }
        }
        if !actions {
            c.alpha = saved;
            return;
        }
        for (place, id, icon, target) in [(0.0, "foot.settings", "settings", Target::Settings), (1.0, "foot.power", "power", Target::Power)] {
            let rect = [buttons_x + 42.0 * place, top + 10.0, 36.0, 36.0];
            let hover = self.hovering(&target);
            widgets::button(c, id, rect, 11.0, Style::Icon(Some("#1D2128")), "", 0.0, 0, hover);
            c.icon(&format!("{id}.icon"), icon, rect[0] + 9.5, rect[1] + 9.5);
            if covered < 0.5 {
                self.card.hits.push(target, rect);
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
            Target::Toggle(Toggle::World) => self.ask(Request::ToggleScene),
            Target::Focus => self.agent.focus = !self.agent.focus,
            Target::WifiChip => self.set_wireless_enabled(!self.control_data().wifi_on),
            Target::BluetoothChip => self.set_bluetooth_powered(!self.control_data().bluetooth_on),
            other => self.wifi_activate(other),
        }
    }

    /// Who is using the microphone, camera or screen: the sample's rows while they are asked for.
    pub fn privacy_shown(&self) -> &[PrivacyRow] {
        if self.agent.privacy { &self.demo.privacy } else { &self.system.privacy }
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

    pub fn slider_drag(&mut self, slider: Slider, point: crate::geom::Point) {
        let Some(hit) = self.card_target_rect(&Target::Slider(slider)) else {
            return;
        };
        let knob = if matches!(slider, Slider::App(_)) { 6.0 } else { 8.0 };
        let track = [hit[0] + knob, hit[1], hit[2] - knob * 2.0, hit[3]];
        self.set_slider(slider, widgets::slider_value_at(track, point.x as f32));
    }

    pub fn slider_scroll(&mut self, slider: Slider, notches: f32) {
        let data = self.control_data();
        let value = match slider {
            Slider::Volume => data.volume,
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
