//! Whether a fullscreen app's own picture can be the screen's, and who holds it meanwhile.

use spatil_hud::night_light::{linear_to_srgb, srgb_to_linear};

/// Why Spatil draws a screen itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    NothingFullscreen,
    SwitchedOff,
    /// A picture once never arrived on the screen.
    NeverArrived,
    CannotAsk,
    Off,
    Locked,
    JustOn,
    Turned,
    Moving,
    Captured,
    Over(&'static str),
    /// The renderer drew more than was known of.
    MoreWasDrawn,
    NoPicture,
    NotAGpuPicture,
    InParts,
    SeeThrough,
    PictureTurned,
    Scaled,
    Format,
    NightLightFades,
    NightLight,
    Refused,
}

impl Why {
    pub fn says(self) -> &'static str {
        match self {
            Self::NothingFullscreen => "no window fills the screen",
            Self::SwitchedOff => "[debug] direct_scanout is off",
            Self::NeverArrived => "a picture that went straight never arrived, so it isn't tried again",
            Self::CannotAsk => "this screen can't be asked what it takes",
            Self::Off => "the screen is off",
            Self::Locked => "the session is locked",
            Self::JustOn => "the screen has only just come on",
            Self::Turned => "the screen is turned",
            Self::Moving => "the window is still moving",
            Self::Captured => "something is being captured",
            Self::Over(what) => what,
            Self::MoreWasDrawn => "more than the window was on the screen",
            Self::NoPicture => "the window has no picture yet",
            Self::NotAGpuPicture => "the picture is in ordinary memory",
            Self::InParts => "the picture is in parts",
            Self::SeeThrough => "the picture may be see-through",
            Self::PictureTurned => "the app turned its picture",
            Self::Scaled => "the picture hasn't as many pixels as the screen",
            Self::Format => "the screen doesn't take this kind of picture",
            Self::NightLightFades => "night light is fading",
            Self::NightLight => "night light is on and the screen can't do it",
            Self::Refused => "the screen refused the picture",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Light {
    Off,
    Fading,
    /// `by_screen`: the screen's own colour table can do it.
    On { by_screen: bool },
}

/// The one picture there is to see of a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picture {
    /// What shows of the buffer, in its pixels: x, y, width, height.
    pub part: [f64; 4],
    /// It reaches from corner to corner of the screen.
    pub covers: bool,
    pub upright: bool,
    pub solid: bool,
    /// The screen lists its format and layout.
    pub taken: bool,
}

/// Everything the rule looks at.
#[derive(Debug, Clone, PartialEq)]
pub struct Sight {
    pub allowed: bool,
    pub never_arrived: bool,
    pub can_ask: bool,
    pub on: bool,
    pub locked: bool,
    /// Drawn at least once since it came on.
    pub drawn: bool,
    pub turned: bool,
    pub fullscreen: bool,
    pub at_rest: bool,
    pub captured: bool,
    /// What else of Spatil's or of other windows shows on it.
    pub over: Option<&'static str>,
    /// In pixels.
    pub screen: (u32, u32),
    pub picture: Result<Picture, Why>,
    pub light: Light,
}

pub fn decide(sight: &Sight) -> Result<Picture, Why> {
    let no = |when: bool, why: Why| if when { Err(why) } else { Ok(()) };
    no(!sight.allowed, Why::SwitchedOff)?;
    no(!sight.fullscreen, Why::NothingFullscreen)?;
    no(sight.never_arrived, Why::NeverArrived)?;
    no(!sight.can_ask, Why::CannotAsk)?;
    no(!sight.on, Why::Off)?;
    no(sight.locked, Why::Locked)?;
    no(!sight.drawn, Why::JustOn)?;
    no(sight.turned, Why::Turned)?;
    no(!sight.at_rest, Why::Moving)?;
    no(sight.captured, Why::Captured)?;
    if let Some(what) = sight.over {
        return Err(Why::Over(what));
    }
    let picture = sight.picture?;
    no(!picture.covers, Why::InParts)?;
    no(!picture.solid, Why::SeeThrough)?;
    no(!picture.upright, Why::PictureTurned)?;
    let [x, y, w, h] = picture.part;
    let whole = [x, y].iter().all(|side| side.fract() == 0.0 && *side >= 0.0);
    no(!whole || (w, h) != (f64::from(sight.screen.0), f64::from(sight.screen.1)), Why::Scaled)?;
    no(!picture.taken, Why::Format)?;
    match sight.light {
        Light::Fading => Err(Why::NightLightFades),
        Light::On { by_screen: false } => Err(Why::NightLight),
        Light::Off | Light::On { by_screen: true } => Ok(picture),
    }
}

/// What a screen may be reading, and what is on its way to it. None on its way: a frame of ours.
#[derive(Debug)]
pub struct OnScreen<T> {
    shown: Vec<T>,
    coming: Option<Option<T>>,
}

impl<T> Default for OnScreen<T> {
    fn default() -> Self {
        Self { shown: Vec::new(), coming: None }
    }
}

impl<T> OnScreen<T> {
    /// `next` is on its way. One that was before it and never landed may be there or not.
    pub fn send(&mut self, next: Option<T>) {
        self.shown.extend(self.coming.replace(next).flatten());
    }

    /// What was on its way is there, and nothing else is.
    pub fn land(&mut self) {
        if let Some(coming) = self.coming.take() {
            self.shown = coming.into_iter().collect();
        }
    }

    /// The screen shows nothing any more.
    pub fn clear(&mut self) {
        (self.shown, self.coming) = (Vec::new(), None);
    }

    pub fn holds(&self, is: impl Fn(&T) -> bool) -> bool {
        self.shown.iter().chain(self.coming.iter().flatten()).any(is)
    }

    /// The newest picture is an app's own.
    pub fn is_straight(&self) -> bool {
        match &self.coming {
            Some(coming) => coming.is_some(),
            None => !self.shown.is_empty(),
        }
    }
}

/// Points the night light's curve is worked out at; between them it is as good as straight.
const KNOTS: usize = 1024;

/// A screen's colour table of `size` steps that does what the night light's pass does: each channel
/// times `mult`, in linear light. The last of the four is unused.
pub fn colour_table(mult: [f32; 3], size: usize) -> Vec<[u16; 4]> {
    let size = size.max(2);
    let knots: Vec<[f32; 3]> = (0..=KNOTS)
        .map(|i| mult.map(|m| linear_to_srgb(srgb_to_linear(i as f32 / KNOTS as f32) * m)))
        .collect();
    (0..size)
        .map(|i| {
            let at = i as f32 / (size - 1) as f32 * KNOTS as f32;
            let below = (at as usize).min(KNOTS - 1);
            let (a, b, t) = (knots[below], knots[below + 1], at - below as f32);
            let [r, g, b] = [0, 1, 2].map(|c| ((a[c] + (b[c] - a[c]) * t) * 65535.0).round() as u16);
            [r, g, b, 0]
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/scanout.rs"]
mod tests;
