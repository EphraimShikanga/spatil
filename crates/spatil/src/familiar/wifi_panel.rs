//! The Wi-Fi selector, laid out from `Wifi.spec.json`.

use crate::renderer::orb::Corner;
use crate::hud::canvas::Canvas;
use crate::familiar::card::{Panel, Target};
use crate::familiar::control::{ControlData, WifiNetwork};
use crate::services::nm::NetRequest;
use crate::familiar::sample::Source;
use crate::familiar::panels::HeadEnd;
use crate::hud::widgets::{self, Style, hex};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use crate::state::SpatilState;

const GAP: f32 = 12.0;
const PAD: f32 = 12.0;
const ROW: f32 = 42.0;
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

const SCAN_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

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

impl SpatilState {
    fn wifi_rows(&self, data: &ControlData) -> Vec<WifiNetwork> {
        if self.fixture.is_some() {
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

    fn wifi_full_height(&self, data: &ControlData) -> f32 {
        let s = self.wifi_sections(data);
        PAD * 2.0 + s.iter().map(|(_, h)| h).sum::<f32>() + GAP * (s.len() as f32 - 1.0)
    }

    /// The list is cut short when the panel would not fit between the orb's insets.
    fn wifi_overflow(&self, data: &ControlData) -> f32 {
        let zone = self.orb_zone();
        let inset = self.wgpu_state.orb.margin;
        (self.wifi_full_height(data) - (zone.size.h as f32 - inset * 2.0)).max(0.0)
    }

    pub fn wifi_panel_height(&self, data: &ControlData) -> f32 {
        self.wifi_full_height(data) - self.wifi_overflow(data)
    }

    pub fn draw_wifi_panel(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, data: &ControlData) {
        let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
        let overflow = self.wifi_overflow(data);
        let mut sections = self.wifi_sections(data);
        if let Some(list) = sections.iter_mut().find(|(s, _)| *s == Section::List) {
            list.1 -= overflow;
        }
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
                    let w = c.text("others.label", "OTHER NETWORKS", x0 + 18.0, y + 2.0, 11.0, 500, 0.6, hex("#9AA3AF"));
                    let rule_x = x0 + 18.0 + w + 10.0;
                    // rgba(255,255,255,.07) over #171B22
                    c.plate("others.rule", [rule_x, y + 9.0, x0 + 362.0 - rule_x, 1.0], 0.0, hex("#272B31"));
                }
                Section::List => {
                    let scroll = self.card.wifi.scroll.clamp(0.0, overflow);
                    self.card.wifi.scroll = scroll;
                    if overflow > 0.0 {
                        c.begin_clip([x0, y, card[2], h]);
                    }
                    self.draw_wifi_list(c, x0, y - scroll, data);
                    if overflow > 0.0 {
                        c.end_clip();
                    }
                }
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
        let back = [x0 + 10.0, top + 4.0, 32.0, 32.0];
        let hover = self.card.hovered == Some(Target::Back);
        widgets::button(c, "head.back", back, 10.0, Style::Icon(None), "", 0.0, 0, hover);
        c.icon("head.back.icon", "back", x0 + 17.0, top + 11.0);
        self.card.hits.push(Target::Back, back);
        c.text("head.title", "Wi-Fi", x0 + 50.0, top + 10.0, 15.0, 600, 0.0, hex("#F2F4F8"));
        let switch = [x0 + 328.0, top + 10.0, widgets::SWITCH_W, widgets::SWITCH_H];
        widgets::switch(c, "head.switch", switch, self.card.wifi_switch.value.clamp(0.0, 1.0));
        self.card.hits.push(Target::WifiSwitch, switch);
    }

    fn draw_wifi_current(&mut self, c: &mut Canvas, x0: f32, top: f32, data: &ControlData) {
        let Some(net) = data.current.as_ref() else {
            return;
        };
        c.plate("current.plate", [x0 + 16.0, top, 348.0, 57.0], 14.0, hex("#1D2128"));
        c.plate("current.chip", [x0 + 28.0, top + 12.5, 32.0, 32.0], 16.0, hex("#4A90E2"));
        c.icon("current.icon", "wifi-current", x0 + 35.5, top + 20.0);
        let (ssid, _) = crate::hud::text::fit(&net.ssid, &c.font, 13.0, 500, 184.5);
        c.text("current.ssid", &ssid, x0 + 72.0, top + 12.0, 13.0, 500, 0.0, hex("#F2F4F8"));
        let security = if net.secured { "Secured" } else { "Open" };
        let (detail, button) = if data.wifi_connecting {
            ("Connecting…".to_string(), "Cancel")
        } else {
            (format!("Connected · {} · {security}", band_name(net.frequency_mhz)), "Disconnect")
        };
        let (detail, _) = crate::hud::text::fit(&detail, &c.font, 11.5, 400, 184.5);
        c.text("current.detail", &detail, x0 + 72.0, top + 30.0, 11.5, 400, 0.0, hex("#9AA3AF"));
        let w = c.measure(button, 12.0, 500, 0.0) + 20.0;
        let rect = [x0 + 352.0 - w, top + 13.5, w, 30.0];
        let hover = self.card.hovered == Some(Target::Disconnect);
        widgets::button(c, "current.disconnect", rect, 9.0, Style::Secondary, button, 12.0, 500, hover);
        self.card.hits.push(Target::Disconnect, rect);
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
            let x = x0 + 16.0;
            if open {
                c.plate(&format!("row.{i}.group"), [x, y, 348.0, EXPANDED], 14.0, hex("#1D2128"));
            } else {
                widgets::row(c, &format!("row.{i}"), [x, y, 348.0, ROW], self.card.hovered.as_ref() == Some(&target));
            }
            self.card.hits.push(target, [x, y, 348.0, ROW]);
            c.icon(&format!("row.{i}.signal"), signal_icon(net.strength), x + 12.0, y + 12.0);
            let width = if net.secured { 268.0 } else { 294.0 };
            let weight = if open { 500 } else { 400 };
            let (ssid, _) = crate::hud::text::fit(&net.ssid, &c.font, 13.0, weight, width);
            c.text(&format!("row.{i}.ssid"), &ssid, x + 42.0, y + 12.0, 13.0, weight, 0.0, hex("#F2F4F8"));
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
        c.text(&format!("row.{i}.password.label"), "Password", x + 12.0, y + 52.0, 11.5, 400, 0.0, hex("#9AA3AF"));
        let input = [x + 12.0, y + 73.0, 324.0, 38.0];
        let focused = self.card.wifi.input_focused;
        let state = self.card.wifi.input.clone();
        widgets::text_input(c, &format!("row.{i}.password"), input, &state, focused);
        self.card.hits.push(Target::Password, input);
        let connect_w = c.measure("Connect", 12.0, 500, 0.0) + 28.0;
        let cancel_w = c.measure("Cancel", 12.0, 500, 0.0) + 28.0;
        let connect = [x + 336.0 - connect_w, y + 121.0, connect_w, 32.0];
        let cancel = [connect[0] - 8.0 - cancel_w, y + 121.0, cancel_w, 32.0];
        let hovered = self.card.hovered.clone();
        widgets::button(c, &format!("row.{i}.cancel"), cancel, 9.0, Style::Secondary, "Cancel", 12.0, 500, hovered == Some(Target::Cancel));
        widgets::button(c, &format!("row.{i}.connect"), connect, 9.0, Style::Accent, "Connect", 12.0, 500, hovered == Some(Target::Connect));
        self.card.hits.push(Target::Cancel, cancel);
        self.card.hits.push(Target::Connect, connect);
    }

    fn draw_wifi_links(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        let hovered = self.card.hovered.clone();
        let hidden_w = c.measure("Hidden network…", 12.0, 400, 0.0);
        let hidden = [x0 + 20.0, top, hidden_w, 28.0];
        widgets::button(c, "hidden", hidden, 0.0, Style::Text, "Hidden network…", 12.0, 400, hovered == Some(Target::HiddenNetwork));
        let settings_w = c.measure("Network settings", 12.0, 400, 0.0);
        let settings = [x0 + 360.0 - settings_w, top, settings_w, 28.0];
        widgets::button(c, "settings", settings, 0.0, Style::Text, "Network settings", 12.0, 400, hovered == Some(Target::NetworkSettings));
        self.card.hits.push(Target::HiddenNetwork, hidden);
        self.card.hits.push(Target::NetworkSettings, settings);
    }

    /// RequestScan now and every 15s while the panel stays open.
    pub fn on_wifi_panel_opened(&mut self) {
        self.card.wifi.scroll = 0.0;
        if self.fixture.is_some() || self.net_requests.is_none() {
            return;
        }
        self.network_request(NetRequest::Scan);
        if self.card.wifi.scan_timer.is_some() {
            return;
        }
        let timer = Timer::from_duration(SCAN_EVERY);
        let token = self.loop_handle.insert_source(timer, |_, _, state: &mut SpatilState| {
            if state.orb_expanded() && state.card.top() == Panel::Wifi {
                state.network_request(NetRequest::Scan);
                TimeoutAction::ToDuration(SCAN_EVERY)
            } else {
                state.card.wifi.scan_timer = None;
                TimeoutAction::Drop
            }
        });
        match token {
            Ok(token) => self.card.wifi.scan_timer = Some(token),
            Err(err) => tracing::warn!("could not start the Wi-Fi rescan timer: {err}"),
        }
    }

    fn launch_network_settings(&mut self) {
        let id = crate::familiar::module::ModuleId::Network;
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

    /// The current-network group shows `net` as "Connecting…" at once; NetworkManager's
    /// state replaces it as soon as the worker hears back.
    fn wifi_begin(&mut self, net: &WifiNetwork) {
        self.card.wifi.expanded = None;
        self.card.wifi.input_focused = false;
        if self.fixture.is_none() {
            self.net.current = Some(net.clone());
            self.net.connecting = true;
        }
    }

    pub fn wifi_activate(&mut self, target: Target) {
        match target {
            Target::WifiSwitch => self.set_wireless_enabled(!self.control_data().wifi_on),
            Target::Disconnect => {
                if self.fixture.is_none() && self.net.connecting {
                    self.net.current = None;
                    self.net.connecting = false;
                }
                self.network_request(NetRequest::Disconnect);
            }
            Target::Network(ssid) => {
                let data = self.control_data();
                let Some(net) = data.networks.iter().find(|n| n.ssid == ssid).cloned() else {
                    return;
                };
                if self.card.wifi.expanded.as_deref() == Some(ssid.as_str()) {
                    return;
                }
                if net.saved {
                    self.wifi_begin(&net);
                    self.network_request(NetRequest::ActivateSaved(ssid));
                } else if net.enterprise {
                    self.launch_network_settings();
                } else if !net.secured {
                    self.wifi_begin(&net);
                    self.network_request(NetRequest::Connect { ssid, psk: None });
                } else {
                    self.card.wifi.expanded = Some(ssid);
                    self.card.wifi.input = crate::hud::widgets::TextInput::password();
                    self.card.wifi.input_focused = true;
                }
            }
            Target::Password => self.card.wifi.input_focused = true,
            Target::Cancel => {
                self.card.wifi.expanded = None;
                self.card.wifi.input_focused = false;
            }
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
        if self.fixture.is_some() {
            return;
        }
        let data = self.control_data();
        let net = data.networks.iter().filter(|n| n.ssid == ssid).max_by_key(|n| n.strength).cloned();
        let net = net.unwrap_or(WifiNetwork { ssid: ssid.clone(), strength: 0, secured: true, enterprise: false, frequency_mhz: 0, saved: false });
        self.wifi_begin(&net);
        self.network_request(NetRequest::Connect { ssid, psk: Some(psk) });
    }

    /// An activation failed for a reason other than the password: the row collapses and the
    /// placeholder-note line says so.
    pub fn wifi_failed(&mut self, ssid: String) {
        if self.card.wifi.expanded.as_deref() == Some(ssid.as_str()) {
            self.card.wifi.expanded = None;
            self.card.wifi.input_focused = false;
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
mod tests {
    use super::*;

    fn ap(ssid: &str, strength: u8) -> WifiNetwork {
        WifiNetwork { ssid: ssid.into(), strength, secured: true, enterprise: false, frequency_mhz: 2412, saved: false }
    }

    #[test]
    fn signal_buckets_follow_the_defined_thresholds() {
        assert_eq!(signal_icon(70), "signal-strong");
        assert_eq!(signal_icon(69), "signal-good");
        assert_eq!(signal_icon(50), "signal-good");
        assert_eq!(signal_icon(30), "signal-fair");
        assert_eq!(signal_icon(29), "signal-weak");
    }

    #[test]
    fn bands_are_named_by_frequency() {
        assert_eq!(band_name(2437), "2.4 GHz");
        assert_eq!(band_name(4899), "2.4 GHz");
        assert_eq!(band_name(5180), "5 GHz");
        assert_eq!(band_name(5924), "5 GHz");
        assert_eq!(band_name(5955), "6 GHz");
    }

    #[test]
    fn access_points_are_deduplicated_filtered_and_sorted() {
        let aps = [ap("Home", 40), ap("", 90), ap("Home", 75), ap("AUDREY", 99), ap("Cafe", 60), ap("Attic", 60)];
        let rows = visible_networks(&aps, Some("AUDREY"));
        let names: Vec<(&str, u8)> = rows.iter().map(|r| (r.ssid.as_str(), r.strength)).collect();
        assert_eq!(names, vec![("Home", 75), ("Attic", 60), ("Cafe", 60)]);
    }
}
