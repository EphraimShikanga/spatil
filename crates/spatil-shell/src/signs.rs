//! The signs on the orb, and what they say in its label and in the control centre.

use spatil_config::{Corner, FocusedOrb};
use spatil_hud::orb::FACE;
use spatil_hud::render::HudRenderer;
use spatil_hud::render::panel::{Dot, PanelInstance};
use spatil_hud::tone::Tone;
use spatil_hud::widgets::{mix, with_alpha};

use crate::Shell;
use crate::low_battery::{Low, battery_shape};
use crate::card::Target;
use crate::sample::PrivacyRow;
use crate::tuck::{CLOCK, CLOCK_IN};

/// The privacy light on a whole orb of the usual size, in a corner and beside the small clock.
pub(crate) const LIGHT: f32 = 12.0;
/// The dark edge that keeps it apart from what is behind it.
pub(crate) const EDGE: f32 = 2.0;
/// A sign at the start of a line.
pub(crate) const IN_A_LINE: f32 = 14.0;
/// Between the small clock and the light beside it.
const BESIDE: f32 = 3.0;

pub(crate) const MICROPHONE_OFF: &str = "Microphone off";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Someone sees or hears you.
    Watched,
    Trouble,
    Battery(Low),
    Alerts { held: bool },
    Timer,
    Awake,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sign {
    pub mark: Mark,
    /// Who it is about; `text` goes on after it.
    pub app: Option<String>,
    pub text: String,
    /// A second line of it.
    pub more: Option<String>,
    pub icon: &'static str,
    pub goes: Option<Target>,
    pub stops: Option<Target>,
}

impl Sign {
    pub(crate) fn new(mark: Mark, text: impl Into<String>) -> Self {
        Self { mark, app: None, text: text.into(), more: None, icon: "", goes: None, stops: None }
    }

    /// In `width`: a long name is cut, never what it does.
    pub(crate) fn line(&self, font: &str, size: f32, width: f32) -> String {
        let fit = |text: &str, width: f32| spatil_hud::text::fit(text, font, size, spatil_hud::text::REGULAR, width).0;
        match &self.app {
            Some(app) => {
                let does = format!(" {}", self.text);
                let room = width - spatil_hud::text::measure(&does, font, size, spatil_hud::text::REGULAR);
                format!("{}{does}", fit(app, room))
            }
            None => fit(&self.text, width),
        }
    }
}

pub(crate) fn does(row: &PrivacyRow) -> &'static str {
    if row.silenced { "can't hear you" } else { row.does }
}

pub(crate) fn alerts_text(alerts: u32, held: bool) -> Option<String> {
    let new = match alerts {
        0 => None,
        1 => Some("1 new alert".to_string()),
        n => Some(format!("{n} new alerts")),
    };
    match (new, held) {
        (Some(new), true) => Some(format!("Focus is on, {new}")),
        (None, true) => Some("Focus is on".to_string()),
        (new, false) => new,
    }
}

impl Shell {
    /// What is going on now, the most important first.
    pub fn signs(&self) -> Vec<Sign> {
        let mut out = Vec::new();
        if let Some(running) = &self.recording {
            let stops = (!running.saving).then_some(Target::RecordingStop);
            out.push(Sign { more: running.adds(), icon: "record", stops, ..Sign::new(Mark::Watched, running.says()) });
        }
        for (i, row) in self.privacy_shown().iter().enumerate() {
            out.push(Sign {
                app: Some(row.app.clone()),
                icon: if row.silenced { crate::level::microphone(true) } else { row.icon },
                goes: Some(Target::PrivacyApp(i)),
                stops: row.stoppable.then_some(Target::PrivacyStop(i)),
                more: row.silenced.then(|| MICROPHONE_OFF.to_string()),
                ..Sign::new(Mark::Watched, does(row))
            });
        }
        out.extend(self.battery_sign());
        out.extend(self.trouble.iter().map(|text| Sign::new(Mark::Trouble, text)));
        let held = self.agent.focus;
        out.extend(alerts_text(self.agent.alerts, held).map(|text| Sign::new(Mark::Alerts { held }, text)));
        if let Some(left) = self.timer_left() {
            out.push(Sign { icon: "timer", stops: Some(Target::TimerStop), ..Sign::new(Mark::Timer, format!("Timer: {left} left")) });
        }
        let awake = self.kept_awake_tooltip();
        if !awake.is_empty() {
            out.push(Sign { icon: "keep-awake", ..Sign::new(Mark::Awake, awake) });
        }
        out
    }

    /// Those the control centre has no tile for.
    pub(crate) fn sign_rows(&self) -> Vec<Sign> {
        let mut rows = self.signs();
        rows.retain(|sign| match sign.mark {
            Mark::Watched | Mark::Timer => true,
            Mark::Awake => !self.kept_by.is_empty(),
            Mark::Trouble | Mark::Battery(_) | Mark::Alerts { .. } => false,
        });
        rows
    }

    /// `mark` as the orb shows it, `size` across.
    pub(crate) fn mark(&self, mark: Mark, centre: [f32; 2], size: f32) -> Vec<PanelInstance> {
        let palette = &self.params.palette;
        let accent = self.params.accent_color;
        let rect = [centre[0] - size * 0.5, centre[1] - size * 0.5, size, size];
        vec![match mark {
            Mark::Battery(low) => return battery_shape(centre, size * 1.2, low, self.low_color(low)).into(),
            Mark::Watched => PanelInstance::dot(centre, Dot::ringed(size, palette.amber)),
            Mark::Alerts { held: false } => PanelInstance::dot(centre, Dot::plain(size * 0.7, accent)),
            Mark::Alerts { held: true } => PanelInstance::dot(centre, Dot::hollow(size * 0.7, palette.quiet)),
            Mark::Trouble => PanelInstance::stroke(rect, size * 0.5 - 1.0, 2.0, 0.33, 0.34, true, palette.amber),
            Mark::Awake => PanelInstance::stroke(rect, size * 0.5 - 1.5, 1.5, 0.0, 1.0, false, accent),
            Mark::Timer => {
                let line = [rect[0], centre[1] - 1.5, size, 3.0];
                PanelInstance::fill(line, 1.5, mix(accent, Tone::Text.rgba(), 0.4))
            }
        }]
    }

    /// Where the light is and how large: on the orb, or in the corner that is left of it.
    fn light(&self) -> Option<([f32; 2], f32)> {
        let (point, out) = (self.corner_point(), self.corner_way());
        let into = |by: f32| [point[0] - out[0] * by, point[1] - out[1] * by];
        if self.away() {
            return Some((into(LIGHT * 0.5 + EDGE), LIGHT));
        }
        self.frame.as_ref()?;
        let [x, y, w, _] = self.orb_rect()?.to_f32();
        let half = w * 0.5;
        let whole = ([x + half, y + half - 21.5 / 28.0 * half * FACE], LIGHT * w / 56.0);
        let small = match self.params.focused {
            _ if self.stands_aside => into(LIGHT * 0.5 + EDGE),
            FocusedOrb::Rim => into(LIGHT.max(self.gap) * 0.5),
            FocusedOrb::Clock => {
                let up = matches!(self.orb_corner(), Corner::BottomLeft | Corner::BottomRight);
                let by = CLOCK * 0.5 + BESIDE + LIGHT * 0.5;
                [into(CLOCK_IN)[0], into(CLOCK)[1] + if up { -by } else { by }]
            }
        };
        let t = self.small();
        let between = |a: f32, b: f32| a + (b - a) * t;
        Some(([between(whole.0[0], small[0]), between(whole.0[1], small[1])], between(whole.1, LIGHT)))
    }

    /// The dots on the orb, over everything else of it.
    pub(crate) fn draw_dots(&self, hud: &mut HudRenderer) {
        let dark = self.params.palette.dark;
        if let Some(frame) = &self.frame {
            let look = &frame.agent;
            let half = frame.rect[2] * 0.5;
            let unit = half * FACE / 28.0;
            let (sin, cos) = frame.facing.sin_cos();
            let centre = [frame.rect[0] + half + sin * 24.04 * unit, frame.rect[1] + half - cos * 24.04 * unit];
            let color = mix(self.params.accent_color, self.params.palette.quiet, look.focus);
            let dot = Dot { core: 1.0 - look.focus, ring: 0.34 * look.focus, ..Dot::plain(8.4 * unit, color) }.on(dark, 1.8 * unit);
            let alpha = look.alert * frame.small[0];
            if alpha > 0.01 {
                hud.panels.push(PanelInstance::dot(centre, dot).alpha(alpha));
            }
            // On a small orb there is no room for it, and the arc is still there.
            let room = frame.small[0] * frame.small[1] * (1.0 - look.fold.max(frame.level.dial));
            if let Some(low) = self.low_battery().filter(|_| room > 0.01) {
                let centre = [frame.rect[0] + half, frame.rect[1] + half + 14.6 * unit];
                let behind = [centre[0] - 11.0 * unit, centre[1] - 7.0 * unit, 22.0 * unit, 14.0 * unit];
                hud.panels.push(PanelInstance::fill(behind, 4.0 * unit, self.params.body_color).alpha(room));
                hud.panels.extend(battery_shape(centre, 17.5 * unit, low, self.low_color(low)).map(|panel| panel.alpha(room)));
            }
        }
        let lit = self.agent.privacy_light();
        if lit > 0.01 && self.params.enabled && !self.locked
            && let Some((centre, size)) = self.light()
        {
            let dot = Dot::ringed(size, self.params.palette.amber).on(with_alpha(dark, 1.0), EDGE);
            hud.panels.push(PanelInstance::dot(centre, dot).alpha(lit));
        }
    }
}

#[cfg(test)]
#[path = "tests/signs.rs"]
mod tests;
