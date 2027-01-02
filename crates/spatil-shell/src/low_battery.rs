//! The two warnings when the battery is low, and the sign that stays as long as it is.

use spatil_hud::canvas::Canvas;
use spatil_hud::render::HudRenderer;
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::Tone;
use spatil_hud::widgets::{self, Style};
use spatil_hud::size::{corner, height, pad, text};

use crate::banner::BannerButton;
use crate::signs::{Mark, Sign};
use crate::system::{Request, WhenEmpty};
use crate::{Next, Shell};

/// How long the first warning stays.
const FIRST_MS: f32 = 10_000.0;
/// With and without room for its button.
const WIDE: f32 = 424.0;
const NARROW: f32 = 340.0;
const LINE: f32 = 17.0;
/// The drawn battery is made for this width.
const SHAPE: f32 = 19.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Low {
    First,
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Supply {
    Draining,
    Plugged,
    /// The system doesn't know it, as for a moment after waking.
    Unsure,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub percent: u8,
    /// Until it is empty.
    pub seconds: Option<u64>,
    pub supply: Supply,
}

#[derive(Default)]
pub struct BatteryRuntime {
    low: Option<Low>,
    percent: u8,
    seconds: Option<u64>,
    /// The worst that was told since the charger was in.
    told: Option<Low>,
    /// The warning that is on the screen, or waits for it.
    out: Option<Low>,
    /// How long that has been shown, and whether it was at the last frame.
    shown_ms: f32,
    shows: bool,
    seen: bool,
}

impl BatteryRuntime {
    /// Takes what the battery says. True: there is a new warning.
    fn read(&mut self, reading: Reading, at: [f32; 2]) -> bool {
        match reading.supply {
            Supply::Plugged => *self = Self::default(),
            Supply::Unsure => {}
            Supply::Draining => {
                let percent = f32::from(reading.percent);
                (self.percent, self.seconds) = (reading.percent, reading.seconds);
                self.low = [Low::Last, Low::First].into_iter().zip([at[1], at[0]]).find(|(_, at)| percent <= *at).map(|(low, _)| low);
                if self.low > self.told {
                    (self.told, self.out, self.shown_ms, self.shows, self.seen) = (self.low, self.low, 0.0, false, false);
                    return true;
                }
            }
        }
        false
    }

    fn lasts(&self) -> Option<String> {
        self.seconds.filter(|seconds| *seconds > 0).map(|seconds| format!("about {}", crate::timer::left(seconds * 1000)))
    }

    pub(crate) fn report(&self) -> serde_json::Value {
        let name = |low: Option<Low>| low.map(|low| if low == Low::Last { "last" } else { "first" });
        serde_json::json!({ "low": name(self.low), "told": name(self.told), "out": name(self.out), "seen": self.seen })
    }
}

/// A battery, `width` across, and how much is in it.
pub(crate) fn battery_shape(centre: [f32; 2], width: f32, low: Low, color: [f32; 4]) -> [PanelInstance; 3] {
    let k = width / SHAPE;
    let (x, y) = (centre[0] - width * 0.5, centre[1] - 5.0 * k);
    let left = if low == Low::Last { 1.2 } else { 3.4 };
    [
        PanelInstance::ring([x + 1.6 * k, y + 1.6 * k, 13.4 * k, 6.8 * k], 1.4 * k, 1.6 * k, color),
        PanelInstance::fill([x + 17.2 * k, y + 3.1 * k, 1.8 * k, 3.8 * k], 0.8 * k, color),
        PanelInstance::fill([x + 2.8 * k, y + 2.8 * k, left * k, 4.4 * k], 0.5 * k, color),
    ]
}

impl Shell {
    /// What the battery says now; none without one.
    pub fn battery_reads(&mut self, reading: Option<Reading>) {
        let had = self.battery.told;
        let plugged = Reading { percent: 100, seconds: None, supply: Supply::Plugged };
        let new = self.battery.read(reading.unwrap_or(plugged), self.theme.battery_warns_at);
        // What is under Alerts is no longer true.
        if had.is_some() && (new || self.battery.told.is_none()) {
            self.ask(Request::BatteryNotice(None));
        }
        if had.is_some() && self.battery.told.is_none() {
            self.leave_again();
        }
    }

    /// The warning that may be shown now.
    pub(crate) fn battery_warns(&self) -> Option<Low> {
        self.battery.out.filter(|_| !self.locked)
    }

    pub fn low_battery(&self) -> Option<Low> {
        self.battery.low
    }

    pub(crate) fn low_color(&self, low: Low) -> [f32; 4] {
        match low {
            Low::First => self.params.palette.amber,
            Low::Last => self.params.palette.red,
        }
    }

    pub(crate) fn battery_sign(&self) -> Option<Sign> {
        let low = self.battery.low?;
        let lasts = self.battery.lasts().map(|lasts| format!(", {lasts}")).unwrap_or_default();
        Some(Sign::new(Mark::Battery(low), format!("Battery low: {}%{lasts}", self.battery.percent)))
    }

    /// Someone has read it, or it has been there long enough.
    fn close_battery(&mut self) {
        if self.battery.out.take().is_some() {
            self.leave_again();
        }
    }

    /// Someone goes on from what was shown over everything.
    pub(crate) fn close_over(&mut self) {
        self.close_timer();
        if self.battery.seen {
            self.close_battery();
        }
    }

    /// `shows`: its banner is the one on the screen.
    pub(crate) fn tick_battery(&mut self, shows: bool, dt_ms: f32) -> Next {
        let passed = self.held_for(self.battery.shows, dt_ms);
        self.battery.shows = shows;
        if !shows {
            return Next::Rest;
        }
        if !std::mem::replace(&mut self.battery.seen, true) {
            self.come_over();
        }
        if self.battery.out != Some(Low::First) {
            return Next::Rest;
        }
        self.battery.shown_ms += passed;
        if self.battery.shown_ms < FIRST_MS {
            return self.after(f64::from(FIRST_MS - self.battery.shown_ms));
        }
        self.close_battery();
        self.ask(Request::BatteryNotice(Some([self.battery_title(), self.battery_lines_of(Low::First)[0].clone()])));
        Next::moving(true)
    }

    fn battery_title(&self) -> String {
        format!("Battery: {}% left", self.battery.percent)
    }

    fn battery_lines_of(&self, low: Low) -> Vec<String> {
        let lasts = self.battery.lasts().map(|lasts| lasts.replacen('a', "A", 1));
        match low {
            Low::First => vec![lasts.unwrap_or_else(|| "It isn\u{2019}t charging".to_string())],
            Low::Last => {
                let then = self.system.power.when_empty.map(|does| match does {
                    WhenEmpty::TurnsOff => "The computer soon turns itself off.",
                    WhenEmpty::Sleeps => "The computer soon goes to sleep.",
                });
                ["Save your work or find the charger."].into_iter().chain(then).map(str::to_string).collect()
            }
        }
    }

    /// The power saver is there, and isn't on.
    fn can_save_power(&self) -> bool {
        self.system.power.modes.is_some_and(|(now, available)| available[0] && now != Some(0))
    }

    pub(crate) fn battery_banner(&self, low: Low) -> [f32; 3] {
        match low {
            Low::First => [if self.can_save_power() { WIDE } else { NARROW }, 80.0, 40.0],
            Low::Last => [WIDE, 116.0 + LINE * self.battery_lines_of(low).len() as f32, 40.0],
        }
    }

    /// Its content from `x`, with what can be pressed.
    pub(crate) fn draw_battery_banner(&mut self, hud: &mut HudRenderer, low: Low, [x, top, width]: [f32; 3], alpha: f32) -> Vec<(BannerButton, [f32; 4])> {
        let mut c = Canvas::new(&self.theme.font, self.hud_log.enabled());
        c.alpha = alpha;
        let last = low == Low::Last;
        let (chip, title) = if last { (top + 22.0, top + 19.0) } else { (top + 25.0, top + 22.5) };
        c.plate("battery.chip", [x, chip, 30.0, 30.0], corner::BUTTON, Tone::Key);
        let color = widgets::with_canvas_alpha(&c, self.low_color(low));
        for (i, panel) in battery_shape([x + 15.0, chip + 15.0], SHAPE, low, color).into_iter().enumerate() {
            c.panel(&format!("battery.shape.{i}"), "sign", panel, None);
        }
        let (left, room) = (x + 42.0, width - 42.0);
        let mut buttons = Vec::new();
        if self.can_save_power() {
            buttons.push((BannerButton::SavePower, "Save power"));
        }
        if last {
            buttons.push((BannerButton::CloseBattery, "Close"));
        }
        let wide = |c: &Canvas, label: &str| c.measure(label, text::ROW, 500, 0.0) + 2.0 * pad::BUTTON;
        let mut at = if last { left } else { x + width - buttons.first().map_or(0.0, |(_, label)| wide(&c, label)) };
        let words = if last { room } else { at - left - 10.0 };
        c.text("battery.title", &self.battery_title(), left, title, text::NORMAL, 500, 0.0, Tone::Text.rgba());
        for (i, line) in self.battery_lines_of(low).iter().enumerate() {
            let line = spatil_hud::text::fit(line, &c.font, text::SMALL, 400, words).0;
            c.text(&format!("battery.line.{i}"), &line, left, title + 18.0 + LINE * i as f32, text::SMALL, 400, 0.0, Tone::QuietOver.rgba());
        }
        let down = if last { top + 60.0 + LINE * self.battery_lines_of(low).len() as f32 } else { top + 22.0 };
        let mut placed = Vec::new();
        for (button, label) in buttons {
            let rect = [at, down, wide(&c, label), height::BANNER_BUTTON];
            widgets::button(&mut c, &format!("battery.{button:?}"), rect, corner::BANNER_BUTTON, Style::Secondary, label, text::ROW, 500, false);
            placed.push((button, rect));
            at += rect[2] + 8.0;
        }
        self.commit_canvas(hud, c);
        placed
    }

    /// A press on its banner. Only its buttons answer to the last one.
    pub(crate) fn press_battery(&mut self, low: Low, button: Option<BannerButton>) {
        if button == Some(BannerButton::SavePower) {
            self.ask(Request::PowerMode(0));
        }
        if low == Low::First || button == Some(BannerButton::CloseBattery) {
            self.close_battery();
        }
    }
}

#[cfg(test)]
#[path = "tests/low_battery.rs"]
mod tests;
