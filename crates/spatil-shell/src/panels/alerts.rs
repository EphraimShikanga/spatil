//! The Alerts destination.

use spatil_config::Corner;
use spatil_hud::canvas::{Align, Canvas};
use spatil_hud::tone::Tone;
use spatil_hud::widgets::{self, Style};
use spatil_hud::size::{corner, height, pad, text, width};

use crate::card::{Panel, Target};
use crate::sample::{Alert, EarlierAlert, Source};
use crate::panels::{self, HeadEnd};
use crate::Shell;
use crate::system::{AlertRequest, Request};

const GAP: f32 = 12.0;
const BODY_LH: f32 = 16.8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Alert(usize),
    EarlierLabel,
    Earlier,
    Empty,
    Foot,
}

/// The empty and absent lines sit at the cards' text edge, where the list they replace would be.
const LIST_TEXT: f32 = 70.0;

fn known_as(alert: &Alert) -> String {
    // The sample's have no number.
    if alert.id > 0 { format!("alert {}", alert.id) } else { format!("alert {} {}", alert.app, alert.title) }
}

fn alert_target(i: usize, alert: &Alert) -> Target {
    if alert.stacked.is_empty() { Target::AlertBody(i) } else { Target::AlertStack(i) }
}

impl Shell {
    /// The Alerts cards: the live ones, or the demo's.
    pub fn alert_cards(&self) -> Vec<Alert> {
        match self.panel_source(Panel::Alerts) {
            Source::Live => self.system.alerts.cards.clone(),
            Source::Demo => self.demo.alerts.clone(),
            Source::Absent => Vec::new(),
        }
    }

    /// What an alert is called, wherever it stands in the list.
    pub(crate) fn alert_name(&self, i: usize) -> Option<String> {
        self.alert_cards().get(i).map(known_as)
    }

    /// The card the alert called `name` is on, or is stacked under.
    pub(crate) fn alert_called(&self, name: &str) -> Option<Target> {
        let has = |alert: &Alert| known_as(alert) == name || alert.stacked.iter().any(|under| known_as(under) == name);
        self.alert_cards().iter().position(has).map(|i| alert_target(i, &self.alert_cards()[i]))
    }

    pub fn earlier_rows(&self) -> Vec<EarlierAlert> {
        match self.panel_source(Panel::Alerts) {
            Source::Live => self.system.alerts.earlier.clone(),
            Source::Demo => self.demo.earlier.clone(),
            Source::Absent => Vec::new(),
        }
    }

    fn alert_body_lines(&self, alert: &Alert) -> usize {
        if alert.body.is_empty() {
            return 0;
        }
        let font = self.theme.font.clone();
        let runs = if alert.markup.is_empty() {
            vec![spatil_hud::canvas::Run::text(alert.body.clone(), 400, [1.0; 4])]
        } else {
            crate::markup::markup_runs(&alert.markup, [1.0; 4])
        };
        spatil_hud::canvas::layout_flow(&runs, &font, text::SMALL, 282.0)
            .last()
            .map_or(0, |f| f.line + 1)
    }

    /// The text column: app line 15, then the title 18 and body when present, 2 apart. A stack's
    /// top card keeps its body to one line at the normal line height (17).
    fn alert_column(&self, alert: &Alert) -> f32 {
        let mut h = 15.0;
        if !alert.title.is_empty() {
            h += 2.0 + 18.0;
        }
        if !alert.body.is_empty() {
            h += 2.0 + if alert.stacked.is_empty() { BODY_LH * self.alert_body_lines(alert) as f32 } else { 17.0 };
        }
        h
    }

    fn alert_card_height(&self, alert: &Alert) -> f32 {
        let mut content = self.alert_column(alert).max(30.0);
        if !alert.actions.is_empty() {
            content += 10.0 + 30.0;
        }
        12.0 + content + 12.0
    }

    fn alert_height(&self, alert: &Alert) -> f32 {
        self.alert_card_height(alert) + if alert.stacked.is_empty() { 0.0 } else { 10.0 }
    }

    fn alerts_sections(&self) -> Vec<(Section, f32)> {
        let (alerts, earlier) = (self.alert_cards(), self.earlier_rows());
        let mut s = vec![(Section::Head, 40.0)];
        if self.panel_source(Panel::Alerts) != Source::Demo && alerts.is_empty() && earlier.is_empty() {
            s.push((Section::Empty, widgets::EMPTY_ROW));
        }
        for (i, alert) in alerts.iter().enumerate() {
            s.push((Section::Alert(i), self.alert_height(alert)));
        }
        if !earlier.is_empty() {
            let n = earlier.len() as f32;
            s.push((Section::EarlierLabel, 17.0));
            s.push((Section::Earlier, 36.0 * n + 2.0 * (n - 1.0)));
        }
        s.push((Section::Foot, 56.0));
        s
    }

    pub fn alerts_height(&self) -> f32 {
        panels::height(&self.alerts_sections().iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    pub fn draw_alerts(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner) {
        let x0 = card[0];
        let date = self.control_data().date;
        let source = self.panel_source(Panel::Alerts);
        let (alerts, earlier) = (self.alert_cards(), self.earlier_rows());
        for (section, top, _) in panels::place(corner, card, &self.alerts_sections(), Section::Foot, GAP) {
            match section {
                Section::Head => {
                    let clear = match source {
                        Source::Demo => !alerts.is_empty(),
                        Source::Live => !alerts.is_empty() || !earlier.is_empty(),
                        Source::Absent => false,
                    };
                    let end = if clear { HeadEnd::Action("Clear all") } else { HeadEnd::None };
                    self.panel_head(c, x0, top, "Alerts", end);
                }
                Section::Empty => {
                    let line = if source == Source::Absent { self.system.alerts.absent.clone() } else { "No notifications".to_string() };
                    widgets::empty_line(c, "empty", x0 + LIST_TEXT, top, &line);
                }
                Section::Alert(i) => {
                    if let Some(alert) = alerts.get(i) {
                        self.draw_alert(c, i, x0, top, alert);
                    }
                }
                Section::EarlierLabel => {
                    widgets::section_label(c, "earlier", x0 + pad::LABEL, top + 2.0, x0 + 362.0, "Earlier", true, None);
                }
                Section::Earlier => {
                    for (i, e) in earlier.iter().enumerate() {
                        let y = top + 38.0 * i as f32;
                        match &e.pixmap {
                            Some(key) => c.pixmap(&format!("earlier.{i}.icon"), key, [x0 + 28.0, y + 10.0, 16.0, 16.0]),
                            None if source == Source::Live => {
                                c.icon_with(&format!("earlier.{i}.icon"), e.icon, x0 + 28.0, y + 10.0, &[(Tone::Text, Tone::Quiet)])
                            }
                            None => c.icon(&format!("earlier.{i}.icon"), e.icon, x0 + 28.0, y + 10.0),
                        }
                        let when_w = c.measure(&e.when, text::LABEL, 400, 0.0);
                        let (text, _) = spatil_hud::text::fit(&e.text, &c.font, text::SMALL, 400, 324.0 - 28.0 - 12.0 - when_w);
                        c.text(&format!("earlier.{i}.text"), &text, x0 + 56.0, y + 9.5, text::SMALL, 400, 0.0, Tone::Quiet.rgba());
                        c.text(&format!("earlier.{i}.when"), &e.when, x0 + 352.0 - when_w, y + 10.5, text::LABEL, 400, 0.0, Tone::Quiet.rgba());
                    }
                }
                Section::Foot => self.draw_foot(c, x0, top, corner, &date, false),
            }
        }
    }

    fn draw_alert(&mut self, c: &mut Canvas, i: usize, x0: f32, top: f32, alert: &Alert) {
        let h = self.alert_card_height(alert);
        let rect = [x0 + pad::CARD, top, width::PLATE, h];
        if !alert.stacked.is_empty() {
            // Depth slivers peek 10px under the card; their top corners hide behind it.
            let bottom = top + h + 10.0;
            c.plate(&format!("stack.{i}.sliver.1"), [x0 + 34.0, bottom - 20.0 - 14.0, 312.0, 34.0], 12.0, Tone::PeepsFar);
            c.plate(&format!("stack.{i}.sliver.0"), [x0 + 25.0, bottom - 25.0 - 14.0, 330.0, 34.0], 13.0, Tone::Peeps);
            c.log_as(&format!("stack.{i}.sliver.1"), [x0 + 34.0, bottom - 20.0, 312.0, 20.0]);
            c.log_as(&format!("stack.{i}.sliver.0"), [x0 + 25.0, bottom - 25.0, 330.0, 20.0]);
        }
        let target = alert_target(i, alert);
        c.plate(&format!("alert.{i}"), rect, corner::PLATE, Tone::Plate);
        self.card.hits.push(target, rect);
        self.card.hits.round(rect, corner::PLATE);
        let (cx, cy) = (x0 + 28.0, top + 12.0);
        c.plate(&format!("alert.{i}.chip"), [cx, cy, 30.0, 30.0], corner::BUTTON, Tone::Key);
        match &alert.pixmap {
            Some(key) => c.pixmap(&format!("alert.{i}.icon"), key, [cx + 7.0, cy + 7.0, 16.0, 16.0]),
            None => c.icon(&format!("alert.{i}.icon"), alert.icon, cx + 7.0, cy + 7.0),
        }
        let tx = x0 + LIST_TEXT;
        let app = if alert.stacked.is_empty() { alert.app.clone() } else { format!("{} · {}", alert.app, alert.stacked.len() + 1) };
        c.text(&format!("alert.{i}.app"), &app, tx, cy, text::LABEL, 400, 0.0, Tone::Quiet.rgba());
        let when_w = c.measure(&alert.when, text::LABEL, 400, 0.0);
        c.text(&format!("alert.{i}.when"), &alert.when, x0 + 352.0 - when_w, cy, text::LABEL, 400, 0.0, Tone::Quiet.rgba());
        let mut y = cy + 15.0;
        if !alert.title.is_empty() {
            let weight = if alert.unread { 500 } else { 400 };
            c.text(&format!("alert.{i}.title"), &alert.title, tx, y + 2.0, text::NORMAL, weight, 0.0, Tone::Text.rgba());
            y += 20.0;
        }
        if !alert.body.is_empty() {
            if !alert.markup.is_empty() && alert.stacked.is_empty() {
                let runs = crate::markup::markup_runs(&alert.markup, Tone::Quiet.rgba());
                c.flow(&format!("alert.{i}.body"), &runs, tx, y + 2.0, 282.0, text::SMALL, BODY_LH, Align::Left);
            } else if alert.stacked.is_empty() {
                c.paragraph(&format!("alert.{i}.body"), &alert.body, tx, y + 2.0, 282.0, text::SMALL, 400, BODY_LH, Tone::Quiet.rgba(), Align::Left);
            } else {
                c.text(&format!("alert.{i}.body"), &alert.body, tx, y + 2.0, text::SMALL, 400, 0.0, Tone::Quiet.rgba());
            }
        }
        if !alert.actions.is_empty() {
            let by = top + 12.0 + self.alert_column(alert).max(30.0) + 10.0;
            let mut bx = tx;
            for (a, label) in alert.actions.iter().enumerate() {
                let w = c.measure(label, text::SMALL, 500, 0.0) + 2.0 * pad::BUTTON;
                let r = [bx, by, w, height::BUTTON];
                let t = Target::AlertAction(i, a);
                let hover = self.hovering(&t);
                let style = if a == 0 { Style::Primary } else { Style::Secondary };
                widgets::button(c, &format!("alert.{i}.action.{a}"), r, corner::BUTTON, style, label, text::SMALL, 500, hover);
                self.card.hits.push(t, r);
                self.card.hits.round(r, corner::BUTTON);
                bx += w + 8.0;
            }
        }
    }

    pub fn alerts_activate(&mut self, target: Target) {
        match self.panel_source(Panel::Alerts) {
            Source::Live => self.alerts_activate_live(target),
            Source::Demo => self.alerts_activate_demo(target),
            Source::Absent => {}
        }
    }

    pub(crate) fn clear_alert(&mut self, i: usize) {
        match self.panel_source(Panel::Alerts) {
            Source::Live => self.ask(Request::Alerts(AlertRequest::Clear(i))),
            Source::Demo if i < self.demo.alerts.len() => drop(self.demo.alerts.remove(i)),
            _ => {}
        }
    }

    fn alerts_activate_live(&mut self, target: Target) {
        self.ask(Request::Alerts(match target {
            Target::HeadAction => AlertRequest::ClearAll,
            Target::AlertAction(i, a) => AlertRequest::Action(i, a),
            Target::AlertStack(i) => AlertRequest::Expand(i),
            Target::AlertBody(i) => AlertRequest::Body(i),
            _ => return,
        }));
    }

    fn alerts_activate_demo(&mut self, target: Target) {
        match target {
            Target::HeadAction => self.demo.clear_alerts(),
            Target::AlertAction(i, a) => self.demo.alert_action(i, a),
            Target::AlertStack(i) => self.demo.expand_stack(i),
            Target::AlertBody(i) => {
                let app = self.demo.alerts.get(i).map(|a| a.app.clone()).unwrap_or_default();
                self.card_note(&app);
            }
            _ => {}
        }
    }
}
