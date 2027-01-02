//! Every colour Spatil draws its own things with, by what it is for.

use std::cell::Cell;
use std::fmt;

use spatil_config::{SpatilConfig, parse_hex_color};

use crate::render::panel::PanelInstance;
use crate::widgets::{mix, to_srgb, with_alpha};

macro_rules! tones {
    ($($(#[$doc:meta])* $name:ident $normal:literal $more:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Tone {
            $($(#[$doc])* $name,)*
        }

        impl Tone {
            pub const ALL: &[Tone] = &[$(Tone::$name,)*];

            /// At normal contrast and with more of it.
            const fn both(self) -> [&'static str; 2] {
                match self {
                    $(Tone::$name => [$normal, $more],)*
                }
            }
        }
    };
}

// The accent's own rows are only what the design has: `Look` puts yours in their place.
tones! {
    // Words and glyphs, from the strongest down.
    Text "#F2F4F8" "#FFFFFF",
    Soft "#C9CFD8" "#F2F4F8",
    /// Quiet words that lie over the world and not on the card.
    QuietOver "#B4BCC8" "#E6EAF0",
    Quiet "#9AA3AF" "#C9CFD8",
    /// A menu row that can't be chosen.
    MenuOff "#8A909B" "#A9B1BD",
    /// A slider that does nothing just now.
    Dim "#7E8693" "#A9B1BD",
    Off "#5F6672" "#A9B1BD",
    /// The days round a month that belong to others.
    OtherDay "#858D9A" "#A9B1BD",
    /// A step of a plan that is still to come.
    Later "#858D9A" "#A9B1BD",
    /// The one white button under the pointer: it can't get lighter.
    TextHover "#D9DEE6" "#D9DEE6",
    /// On something light.
    DarkInk "#0F1216" "#000000",
    /// On the accent.
    OnAccent "#0F1216" "#FFFFFF",
    /// The bars a signal doesn't have.
    NoSignal "#4A5160" "#7C8694",
    /// An icon without a colour of its own.
    Bare "currentColor" "currentColor",

    // What they stand on.
    Card "#171B22" "#0B0D11",
    CardLine "#25292F" "#7C8694",
    /// The card that lies behind while you are deeper in.
    Band "#12151A" "#050609",
    Plate "#1D2128" "#12151A",
    PlateHover "#23272E" "#232932",
    OfferHover "#23272F" "#232932",
    /// A plate that only holds rows: they have the edges.
    Bed "#1D2128" "#0B0D11",
    /// One of several, the chosen one.
    Chosen "#2E333B" "#232932",
    /// A track inside a plate.
    Groove "#14171C" "#050609",
    Key "#2B3037" "#1A1E24",
    KeyHover "#333841" "#2E3640",
    /// A button on a window under the pointer.
    KeyLit "#3A414A" "#2E3640",
    /// A round button, off.
    Round "#262B33" "#1A1E24",
    RoundHover "#2E333B" "#2E3640",
    /// The button on a question, and a switch that is off.
    Raised "#343A43" "#1A1E24",
    RaisedHover "#3C434D" "#2E3640",
    /// A question inside a panel.
    Question "#252A32" "#171B21",
    /// Where you type, and what looks into something.
    Well "#0F1216" "#000000",
    /// Behind a window's name in the world.
    NamePlate "#16191E" "#000000",
    Strip "#22272F" "#0B0D11",
    Watched "#231E16" "#1A1408",
    WatchedKey "#3A3120" "#2A220D",
    /// Behind a lock that has nothing to show.
    Locked "#0A0A0C" "#0A0A0C",

    // Lines and rings.
    SliderTrack "#2B3037" "#6F7885",
    RingTrack "#3F4349" "#6F7885",
    /// A mark that isn't filled yet.
    Hollow "#5F6672" "#9AA3AF",
    HollowFaint "#3A404A" "#7C8694",
    Divider "#272B31" "#3F4650",
    /// Where a list goes on beyond what is in sight.
    Cut "#2B3037" "#7C8694",

    // What says something by its colour, always with a shape or a word beside it.
    Accent "#4A90E2" "#4A90E2",
    AccentHover "#5B9BE6" "#5B9BE6",
    /// A button with words on it.
    AccentKey "#4A90E2" "#0C0F13",
    AccentKeyHover "#5B9BE6" "#232932",
    /// A line, a ring or a sign of its own.
    AccentLine "#4A90E2" "#4A90E2",
    /// The knob of a switch that is on.
    Knob "#F2F4F8" "#FFFFFF",
    /// Round what can be pressed, with more contrast.
    Edge "#7C8694" "#7C8694",
    Amber "#F5A524" "#F5A524",
    Red "#FF6369" "#FF6369",

    White "#FFFFFF" "#FFFFFF",
    Black "#000000" "#000000",

    // Small drawings of windows and screens.
    ArtGlass "#0F1216" "#0F1216",
    ArtBar "#1A1E25" "#1A1E25",
    ArtLineLit "#2E333B" "#9AA3AF",
    ArtLine "#262B33" "#6F7885",
    ArtWindow "#3A404A" "#6F7885",
    ArtWindowAside "#30363F" "#59626F",
    ArtWindowEdge "#4A515C" "#9AA3AF",
    ArtFloor "#0C0E11" "#0C0E11",
    ArtHere "#252A33" "#7C8694",
    ArtNear "#2C323C" "#59626F",
    ArtFar "#20242B" "#454D59",
    /// The windows in the pictures of the two worlds: in Strata, in Aether.
    ArtStrata "#2B313B" "#2B313B",
    ArtStrataAside "#242A33" "#242A33",
    ArtAether "#20252E" "#20252E",
    ArtAetherAside "#1C2028" "#1C2028",
    ArtSlab "#1D2128" "#1D2128",
    ArtSlabChosen "#2E333B" "#2E333B",
    ArtSlabEdge "#14171C" "#14171C",
    ArtSlabChosenEdge "#1A1E24" "#1A1E24",
    /// The edge between two parts of an orb that stands aside.
    Tab "#AEB6C2" "#E6EAF0",
    /// The cards that peep out under a stack, the nearer first.
    Peeps "#1A1E24" "#12151A",
    PeepsFar "#181B21" "#0F1216",
    /// The orb's face in a picture of it.
    OrbFace "#12161C" "#12161C",
    /// Under the pointer, and while you are away.
    OrbFaceHover "#1A1F27" "#1A1F27",
    OrbFaceAway "#0C0E12" "#0C0E12",
    OrbHand "#F3F5F8" "#F3F5F8",
    OrbHandAway "#D7E3F2" "#D7E3F2",
    /// The middle of its hands, and round its dots.
    OrbDark "#0B0D10" "#0B0D10",
    /// Where a record's cover goes while there is none.
    NoCover "#C2703D" "#C2703D",

    // The Settings window.
    Window "#15181E" "#0B0D11",
    Side "#111419" "#050609",
    Group "#1A1E24" "#12151A",
    Here "#1F242C" "#232932",
}

/// How things look: the contrast, and the accent with what follows from it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub more: bool,
    accent: [f32; 4],
    hover: [f32; 4],
    on: [f32; 4],
    knob: [f32; 4],
    line: [f32; 4],
}

/// The least a line or a sign stands out from what is behind it, and the least words do.
const SEEN: f32 = 3.0;
const READ: f32 = 4.5;
/// The least a knob does at normal contrast: the design's own is at 2.9.
const KNOB: f32 = 2.5;

thread_local! {
    static LOOK: Cell<Look> = Cell::new(Look::new(false, Tone::Accent.design()));
}

impl Look {
    pub fn from_config(config: &SpatilConfig) -> Self {
        Self::new(config.seeing.more_contrast(), &config.shell.accent)
    }

    pub fn new(more: bool, accent: &str) -> Self {
        let accent = parse_hex_color(accent);
        let on = ink_on(accent);
        let light = luminance(on) > 0.5;
        let away = if light { [0.0, 0.0, 0.0, 1.0] } else { [1.0; 4] };
        // More contrast never makes a line fainter, so it has to be seen on the lighter grounds too.
        let behind = [Tone::Plate, Tone::Card].map(|tone| parse_hex_color(tone.design()));
        let line = (0..=100).map(|i| mix(accent, [1.0; 4], i as f32 / 100.0)).find(|line| behind.iter().all(|behind| contrast(*line, *behind) >= SEEN));
        let white = parse_hex_color(Tone::Knob.both()[more as usize]);
        Self {
            more,
            accent,
            hover: mix(accent, away, 0.1),
            on,
            knob: if contrast(white, accent) >= if more { SEEN } else { KNOB } { white } else { on },
            line: line.unwrap_or([1.0; 4]),
        }
    }

    /// What this thread draws with from now on.
    pub fn wear(self) {
        LOOK.set(self);
    }

    /// What this thread draws with.
    pub fn worn() -> Self {
        LOOK.get()
    }

    /// Tells two looks apart in the name of something that is kept.
    pub fn name(self) -> String {
        format!("{}{}", if self.more { "more" } else { "" }, hex_of(self.accent))
    }
}

/// Dark or white, whichever has more contrast on `back`; black or white where neither is enough.
pub fn ink_on(back: [f32; 4]) -> [f32; 4] {
    let better = |dark: [f32; 4]| if contrast(dark, back) >= contrast([1.0; 4], back) { dark } else { [1.0; 4] };
    let ink = better(parse_hex_color(Tone::DarkInk.design()));
    if contrast(ink, back) >= READ { ink } else { better([0.0, 0.0, 0.0, 1.0]) }
}

fn luminance(c: [f32; 4]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// How far apart two colours are, from 1 to 21, as WCAG counts it.
pub fn contrast(a: [f32; 4], b: [f32; 4]) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// How what can be pressed or is chosen is outlined with more contrast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Plain,
    Chosen,
    Accent,
}

impl Edge {
    pub fn width(self) -> f32 {
        match self {
            Self::Plain => 1.25,
            Self::Accent => 2.0,
            Self::Chosen => 2.5,
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Self::Plain => Tone::Edge,
            Self::Accent => Tone::AccentLine,
            Self::Chosen => Tone::White,
        }
    }

    /// The outline itself, for what isn't drawn on a canvas. None at normal contrast.
    pub fn round(self, rect: [f32; 4], radius: f32, alpha: f32) -> Option<PanelInstance> {
        let radius = radius.min(rect[2].min(rect[3]) * 0.5);
        Look::worn().more.then(|| PanelInstance::outline(rect, radius, self.width(), with_alpha(self.tone().rgba(), alpha)))
    }
}

/// A colour, and what it is for if it has a name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paint {
    pub rgba: [f32; 4],
    pub tone: Option<Tone>,
}

impl From<Tone> for Paint {
    fn from(tone: Tone) -> Self {
        Self { rgba: tone.rgba(), tone: Some(tone) }
    }
}

impl From<[f32; 4]> for Paint {
    fn from(rgba: [f32; 4]) -> Self {
        Self { rgba, tone: None }
    }
}

impl Tone {
    /// As the design has it, and as it stands in the icons' files.
    pub const fn design(self) -> &'static str {
        self.both()[0]
    }

    pub fn rgba(self) -> [f32; 4] {
        let look = Look::worn();
        match self {
            Self::Accent => look.accent,
            Self::AccentHover => look.hover,
            Self::AccentKey if !look.more => look.accent,
            Self::AccentKeyHover if !look.more => look.hover,
            Self::AccentLine => look.line,
            Self::OnAccent => look.on,
            Self::Knob => look.knob,
            _ => parse_hex_color(self.both()[look.more as usize]),
        }
    }

    /// The words on `AccentKey`.
    pub fn on_key() -> [f32; 4] {
        let look = Look::worn();
        if look.more { [1.0; 4] } else { look.on }
    }

    /// The edge a plate of it has. None at normal contrast.
    pub fn edge(self) -> Option<Edge> {
        if !Look::worn().more {
            return None;
        }
        match self {
            Self::Plate | Self::PlateHover | Self::OfferHover | Self::Key | Self::KeyHover | Self::KeyLit => Some(Edge::Plain),
            Self::Round | Self::RoundHover | Self::Raised | Self::RaisedHover | Self::Well | Self::Watched | Self::WatchedKey | Self::Group => Some(Edge::Plain),
            Self::Chosen | Self::Question | Self::Here => Some(Edge::Chosen),
            Self::Accent | Self::AccentHover | Self::AccentKey | Self::AccentKeyHover => Some(Edge::Accent),
            _ => None,
        }
    }

    /// sRGB, blue first, as pictures have it.
    pub fn bgr(self) -> [u8; 3] {
        let [r, g, b] = srgb(self.rgba());
        [b, g, r]
    }

    /// The same under the pointer.
    pub fn hovered(self) -> Self {
        match self {
            Self::Key => Self::KeyHover,
            Self::Round => Self::RoundHover,
            Self::Raised => Self::RaisedHover,
            Self::Text => Self::TextHover,
            Self::Accent => Self::AccentHover,
            Self::AccentKey => Self::AccentKeyHover,
            Self::Quiet | Self::QuietOver => Self::Text,
            _ => Self::PlateHover,
        }
    }

    /// What a colour in an icon's file stands for, if it follows the look.
    pub fn in_icon(hex: &str) -> Option<Self> {
        [Self::Text, Self::Soft, Self::Quiet, Self::AccentLine, Self::DarkInk, Self::NoSignal].into_iter().find(|tone| tone.design() == hex)
    }
}

/// `tone` as a colour to draw with.
pub fn paint(tone: Tone) -> [f32; 4] {
    tone.rgba()
}

fn srgb(c: [f32; 4]) -> [u8; 3] {
    [c[0], c[1], c[2]].map(|c| (to_srgb(c) * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn hex_of(c: [f32; 4]) -> String {
    let [r, g, b] = srgb(c);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// As it is written in markup.
impl fmt::Display for Tone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bare => f.write_str(self.design()),
            _ => f.write_str(&hex_of(self.rgba())),
        }
    }
}

#[cfg(test)]
#[path = "tests/tone.rs"]
mod tests;
