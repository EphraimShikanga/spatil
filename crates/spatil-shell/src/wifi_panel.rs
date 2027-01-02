//! The Wi-Fi selector.

use spatil_config::Corner;
use spatil_hud::canvas::Canvas;
use spatil_hud::tone::{Edge, Tone};
use spatil_hud::widgets::{self, Style};
use spatil_hud::size::{LINE, corner, gap, height, pad, text, width};

use crate::card::{Panel, Target};
use crate::control::{ControlData, WifiNetwork};
use crate::sample::Source;
use crate::panels::HeadEnd;
use crate::Shell;
use crate::system::{Request, WifiRequest};

const GAP: f32 = 12.0;
const PAD: f32 = pad::PANEL;
const ROW: f32 = height::ROW;
const EXPANDED: f32 = 165.0;
const ROW_GAP: f32 = 2.0;
/// Where a row's SSID starts, card-relative: the list's text edge.
const LIST_TEXT: f32 = 58.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Header,
    Current,
    Label,
    List,
    Links,
    /// "No Wi-Fi adapter", in place of everything between the head and the Foot.
    Absent,
    Foot,
}

/// "Connected · 5 GHz · Secured": 2.4 GHz below 4900 MHz, 5 GHz below 5925, 6 GHz above.
pub fn band_name(mhz: u32) -> &'static str {
    match mhz {
        0..4900 => "2.4 GHz",
        4900..5925 => "5 GHz",
        _ => "6 GHz",
    }
}

/// The design's four signal glyphs: Strong ≥70, Good ≥50, Fair ≥30, Weak below.
pub fn signal_icon(strength: u8) -> &'static str {
    match strength {
        70.. => "signal-strong",
        50..70 => "signal-good",
        30..50 => "signal-fair",
        _ => "signal-weak",
    }
}

/// Access points as the list shows them: one row per SSID (the strongest), no empty SSIDs,
/// not the current network, strongest first.
pub fn visible_networks(aps: &[WifiNetwork], current: Option<&str>) -> Vec<WifiNetwork> {
    let mut best: Vec<WifiNetwork> = Vec::new();
    for ap in aps.iter().filter(|ap| !ap.ssid.is_empty() && Some(ap.ssid.as_str()) != current) {
        match best.iter_mut().find(|b| b.ssid == ap.ssid) {
            Some(b) if b.strength < ap.strength => *b = ap.clone(),
            Some(_) => {}
            None => best.push(ap.clone()),
        }
    }
    best.sort_by(|a, b| b.strength.cmp(&a.strength).then_with(|| a.ssid.cmp(&b.ssid)));
    best
}

impl Shell {
    fn wifi_rows(&self, data: &ControlData) -> Vec<WifiNetwork> {
        if self.sampled {
            // The design lists its sample networks in its own order.
            return data.networks.clone();
        }
        visible_networks(&data.networks, data.current.as_ref().map(|n| n.ssid.as_str()))
    }

    fn wifi_list_height(&self, data: &ControlData) -> f32 {
        let rows = self.wifi_rows(data);
        if rows.is_empty() {
            return widgets::EMPTY_ROW;
        }
        let expanded = self.card.wifi.expanded.as_deref();
        let h: f32 = rows.iter().map(|r| if Some(r.ssid.as_str()) == expanded { EXPANDED } else { ROW }).sum();
        h + ROW_GAP * rows.len().saturating_sub(1) as f32
    }

    fn wifi_sections(&self, data: &ControlData) -> Vec<(Section, f32)> {
        let mut s = vec![(Section::Header, 40.0)];
        if self.panel_source(Panel::Wifi) == Source::Absent {
            s.push((Section::Absent, widgets::EMPTY_ROW));
        } else if data.wifi_on {
            if data.current.is_some() {
                s.push((Section::Current, 57.0));
            }
            s.push((Section::Label, 17.0));
            s.push((Section::List, self.wifi_list_height(data)));
            s.push((Section::Links, 28.0));
        }
        s.push((Section::Foot, 56.0));
        s
    }

    pub fn wifi_panel_height(&self, data: &ControlData) -> f32 {
        let s = self.wifi_sections(data);
        PAD * 2.0 + s.iter().map(|(_, h)| h).sum::<f32>() + GAP * (s.len() as f32 - 1.0)
    }

    pub fn draw_wifi_panel(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, data: &ControlData) {
        let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
        let mut sections = self.wifi_sections(data);
        if !bottom {
            // Stacked from the orb, but the PanelHead stays beside the Foot (asked by the user).
            let foot = sections.pop();
            sections.splice(0..0, foot);
        }
        let x0 = card[0];
        let mut y = card[1] + PAD;
        for (section, h) in sections {
            match section {
                Section::Header => self.draw_wifi_header(c, x0, y, data),
                Section::Current => self.draw_wifi_current(c, x0, y, data),
                Section::Label => {
                    let w = c.text("others.label", "OTHER NETWORKS", x0 + pad::LABEL, y + 2.0, text::LABEL, 500, 0.6, Tone::Quiet.rgba());
                    let rule_x = x0 + pad::LABEL + w + 10.0;
                    // rgba(255,255,255,.07) over #171B22
                    c.plate("others.rule", [rule_x, y + 9.0, x0 + 362.0 - rule_x, LINE], 0.0, Tone::Divider);
                }
                Section::List => self.draw_wifi_list(c, x0, y, data),
                Section::Links => self.draw_wifi_links(c, x0, y),
                Section::Absent => widgets::empty_line(c, "empty", x0 + LIST_TEXT, y, "No Wi-Fi adapter"),
                Section::Foot => self.draw_foot(c, x0, y, corner, &data.date, false),
            }
            y += h + GAP;
        }
    }

    fn draw_wifi_header(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        if self.panel_source(Panel::Wifi) == Source::Absent {
            return self.panel_head(c, x0, top, "Wi-Fi", HeadEnd::None);
        }
        if data.wifi_blocked {
            return self.panel_head(c, x0, top, "Wi-Fi", HeadEnd::DisabledSwitch);
        }
        let knob = self.card.wifi_switch.value.clamp(0.0, 1.0);
        self.panel_head(c, x0, top, "Wi-Fi", HeadEnd::SwitchAt(knob, Target::WifiSwitch));
    }

    fn draw_wifi_current(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let Some(net) = data.current.as_ref() else {
            return;
        };
        widgets::group(c, "current.plate", x0, top, 57.0);
        c.plate("current.chip", [x0 + 28.0, top + 12.5, 32.0, 32.0], 16.0, Tone::Accent);
        c.icon_with("current.icon", "wifi-current", x0 + 35.5, top + 20.0, &[(Tone::Text, Tone::OnAccent)]);
        let (ssid, _) = spatil_hud::text::fit(&net.ssid, &c.font, text::NORMAL, 500, 184.5);
        c.text("current.ssid", &ssid, x0 + 72.0, top + 12.0, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        let security = if net.secured { "Secured" } else { "Open" };
        let (detail, button) = if data.wifi_connecting {
            ("Connecting…".to_string(), "Cancel")
        } else {
            (format!("Connected · {} · {security}", band_name(net.frequency_mhz)), "Disconnect")
        };
        let (detail, _) = spatil_hud::text::fit(&detail, &c.font, text::DETAIL, 400, 184.5);
        c.text("current.detail", &detail, x0 + 72.0, top + 30.0, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        let w = c.measure(button, text::SMALL, 500, 0.0) + 20.0;
        let rect = [x0 + 352.0 - w, top + 13.5, w, height::BUTTON];
        let hover = self.card.hovered == Some(Target::Disconnect);
        widgets::button(c, "current.disconnect", rect, corner::BUTTON, Style::Secondary, button, text::SMALL, 500, hover);
        self.card.hits.push(Target::Disconnect, rect);
        self.card.hits.round(rect, corner::BUTTON);
    }

    fn draw_wifi_list(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let mut y = top;
        let expanded = self.card.wifi.expanded.clone();
        let rows = self.wifi_rows(data);
        if rows.is_empty() {
            widgets::empty_line(c, "empty", x0 + LIST_TEXT, y, "No networks found");
        }
        for (i, net) in rows.iter().enumerate() {
            let target = Target::Network(net.ssid.clone());
            let open = expanded.as_deref() == Some(net.ssid.as_str());
            let x = x0 + pad::CARD;
            if open {
                widgets::group(c, &format!("row.{i}.group"), x0, y, EXPANDED);
                self.card.scroll.wants(target.clone(), [x, y, width::PLATE, EXPANDED]);
                c.edge([x, y, width::PLATE, EXPANDED], corner::PLATE, Edge::Chosen);
            } else {
                widgets::row(c, &format!("row.{i}"), [x, y, width::PLATE, ROW], self.card.hovered.as_ref() == Some(&target));
            }
            self.card.hits.push(target, [x, y, width::PLATE, ROW]);
            self.card.hits.round([x, y, width::PLATE, ROW], corner::ROW);
            c.icon(&format!("row.{i}.signal"), signal_icon(net.strength), x + 12.0, y + 12.0);
            let width = if net.secured { 268.0 } else { 294.0 };
            let weight = if open { 500 } else { 400 };
            let (ssid, _) = spatil_hud::text::fit(&net.ssid, &c.font, text::NORMAL, weight, width);
            c.text(&format!("row.{i}.ssid"), &ssid, x + 42.0, y + 12.0, text::NORMAL, weight, 0.0, Tone::Text.rgba());
            if net.secured {
                c.icon(&format!("row.{i}.lock"), "lock", x + 322.0, y + 14.0);
            }
            if open {
                self.draw_password(c, i, x, y);
                y += EXPANDED + ROW_GAP;
            } else {
                y += ROW + ROW_GAP;
            }
        }
    }

    fn draw_password(&mut self, c: &mut Canvas, i: usize, x: f32, y: f32) {
        c.text(&format!("row.{i}.password.label"), "Password", x + 12.0, y + 52.0, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
        let input = [x + pad::INSIDE, y + 73.0, 324.0, 38.0];
        let focused = self.card.wifi.input_focused;
        let state = self.card.wifi.input.clone();
        widgets::text_input(c, &format!("row.{i}.password"), input, &state, focused, self.ringed(&Target::Password));
        self.card.hits.push(Target::Password, input);
        let connect_w = c.measure("Connect", text::SMALL, 500, 0.0) + 2.0 * pad::BUTTON;
        let cancel_w = c.measure("Cancel", text::SMALL, 500, 0.0) + 2.0 * pad::BUTTON;
        let connect = [x + 336.0 - connect_w, y + 121.0, connect_w, height::ANSWER];
        let cancel = [connect[0] - gap::BUTTONS - cancel_w, y + 121.0, cancel_w, height::ANSWER];
        let hovered = self.card.hovered.clone();
        widgets::button(c, &format!("row.{i}.cancel"), cancel, corner::BUTTON, Style::Secondary, "Cancel", text::SMALL, 500, hovered == Some(Target::Cancel));
        widgets::button(c, &format!("row.{i}.connect"), connect, corner::BUTTON, Style::Accent, "Connect", text::SMALL, 500, hovered == Some(Target::Connect));
        self.card.hits.push(Target::Cancel, cancel);
        self.card.hits.round(cancel, corner::BUTTON);
        self.card.hits.push(Target::Connect, connect);
        self.card.hits.round(connect, corner::BUTTON);
    }

    fn draw_wifi_links(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        let hovered = self.card.hovered.clone();
        let hidden_w = c.measure("Hidden network…", text::SMALL, 400, 0.0);
        let hidden = [x0 + 20.0, top, hidden_w, height::WORDS];
        widgets::button(c, "hidden", hidden, 0.0, Style::Text, "Hidden network…", text::SMALL, 400, hovered == Some(Target::HiddenNetwork));
        let settings_w = c.measure("Network settings", text::SMALL, 400, 0.0);
        let settings = [x0 + 360.0 - settings_w, top, settings_w, height::WORDS];
        widgets::button(c, "settings", settings, 0.0, Style::Text, "Network settings", text::SMALL, 400, hovered == Some(Target::NetworkSettings));
        self.card.hits.push(Target::HiddenNetwork, hidden);
        self.card.hits.round(widgets::beside(hidden), corner::WORDS);
        self.card.hits.push(Target::NetworkSettings, settings);
        self.card.hits.round(widgets::beside(settings), corner::WORDS);
    }

    fn launch_network_settings(&mut self) {
        self.ask(Request::Launch(crate::module::ModuleId::Network));
    }

    /// The open row closes. The keys go on from it.
    pub(crate) fn wifi_fold(&mut self) {
        self.card.wifi.input_focused = false;
        if let Some(ssid) = self.card.wifi.expanded.take() {
            self.jump_to(Target::Network(ssid));
        }
    }

    pub(crate) fn wifi_password_focused(&self) -> bool {
        self.orb_expanded() && self.card.top() == Panel::Wifi && self.card.wifi.input_focused
    }

    /// Asks to join; the host shows the network as "Connecting…" at once.
    fn wifi_join(&mut self, request: WifiRequest) {
        self.wifi_fold();
        self.ask(Request::Wifi(request));
    }

    pub fn wifi_activate(&mut self, target: Target) {
        match target {
            Target::WifiSwitch => self.set_wireless_enabled(!self.control_data().wifi_on),
            Target::Disconnect => self.ask(Request::Wifi(WifiRequest::Disconnect)),
            Target::Network(ssid) => {
                let data = self.control_data();
                let Some(net) = data.networks.iter().find(|n| n.ssid == ssid).cloned() else {
                    return;
                };
                if self.card.wifi.expanded.as_deref() == Some(ssid.as_str()) {
                    return;
                }
                if net.saved {
                    self.wifi_join(WifiRequest::Saved(net));
                } else if net.enterprise {
                    self.launch_network_settings();
                } else if !net.secured {
                    self.wifi_join(WifiRequest::Join { network: net, password: None });
                } else {
                    self.card.wifi.expanded = Some(ssid);
                    self.card.wifi.input = spatil_hud::widgets::TextInput::password();
                    self.card.wifi.input_focused = true;
                }
            }
            Target::Password => self.card.wifi.input_focused = true,
            Target::Cancel => self.wifi_fold(),
            Target::Connect => self.wifi_connect_expanded(),
            Target::HiddenNetwork => self.card_note("Hidden network"),
            Target::NetworkSettings => self.launch_network_settings(),
            _ => {}
        }
    }

    /// Connect with the typed password; a wrong one comes back as the amber ring.
    pub fn wifi_connect_expanded(&mut self) {
        let Some(ssid) = self.card.wifi.expanded.clone() else {
            return;
        };
        let psk = self.card.wifi.input.text.clone();
        self.card.wifi.input_focused = false;
        if self.sampled {
            return;
        }
        let data = self.control_data();
        let net = data.networks.iter().filter(|n| n.ssid == ssid).max_by_key(|n| n.strength).cloned();
        let net = net.unwrap_or(WifiNetwork { ssid: ssid.clone(), strength: 0, secured: true, enterprise: false, frequency_mhz: 0, saved: false });
        self.wifi_join(WifiRequest::Join { network: net, password: Some(psk) });
    }

    /// An activation failed for a reason other than the password: the row collapses and the
    /// placeholder-note line says so.
    pub fn wifi_failed(&mut self, ssid: String) {
        if self.card.wifi.expanded.as_deref() == Some(ssid.as_str()) {
            self.wifi_fold();
        }
        if self.orb_expanded() {
            self.card_message(format!("Couldn't connect to {ssid}"));
        }
    }

    /// NetworkManager rejected the password for `ssid`: reopen its row with the amber ring.
    pub fn wifi_wrong_password(&mut self, ssid: String) {
        if self.card.top() != Panel::Wifi {
            return;
        }
        self.card.wifi.expanded = Some(ssid);
        self.card.wifi.input.error = true;
        self.card.wifi.input_focused = true;
    }
}

#[cfg(test)]
#[path = "tests/wifi_panel.rs"]
mod tests;
