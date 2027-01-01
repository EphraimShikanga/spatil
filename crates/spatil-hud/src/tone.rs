//! Every colour Spatil draws its own things with, by what it is for.

use std::fmt;

use spatil_config::parse_hex_color;

macro_rules! tones {
    ($($(#[$doc:meta])* $name:ident $normal:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Tone {
            $($(#[$doc])* $name,)*
        }

        impl Tone {
            pub const ALL: &[Tone] = &[$(Tone::$name,)*];

            /// As the design has it, and as it stands in the icons' files.
            pub const fn design(self) -> &'static str {
                match self {
                    $(Tone::$name => $normal,)*
                }
            }
        }
    };
}

tones! {
    // Words and glyphs, from the strongest down.
    Text "#F2F4F8",
    Soft "#C9CFD8",
    /// Quiet words that lie over the world and not on the card.
    QuietOver "#B4BCC8",
    Quiet "#9AA3AF",
    /// A menu row that can't be chosen.
    MenuOff "#8A909B",
    /// A slider that does nothing just now.
    Dim "#7E8693",
    Off "#5F6672",
    /// The days round a month that belong to others.
    OtherDay "#5F6672",
    /// A step of a plan that is still to come.
    Later "#5F6672",
    /// On something light.
    DarkInk "#0F1216",
    /// On the accent.
    OnAccent "#F2F4F8",
    /// An icon without a colour of its own.
    Bare "currentColor",

    // What they stand on.
    Card "#171B22",
    CardLine "#25292F",
    /// The card that lies behind while you are deeper in.
    Band "#12151A",
    Plate "#1D2128",
    PlateHover "#23272E",
    OfferHover "#23272F",
    /// One of several, the chosen one.
    Chosen "#2E333B",
    /// A track inside a plate.
    Groove "#14171C",
    Key "#2B3037",
    KeyHover "#333841",
    /// A button on a window under the pointer.
    KeyLit "#3A414A",
    /// A round button, off.
    Round "#262B33",
    RoundHover "#2E333B",
    /// The button on a question, and a switch that is off.
    Raised "#343A43",
    /// A question inside a panel.
    Question "#252A32",
    /// Where you type, and what looks into something.
    Well "#0F1216",
    /// Behind a window's name in the world.
    NamePlate "#16191E",
    Strip "#22272F",
    Watched "#231E16",
    WatchedKey "#3A3120",
    /// Behind a lock that has nothing to show.
    Locked "#0A0A0C",

    // Lines and rings.
    SliderTrack "#2B3037",
    RingTrack "#3F4349",
    /// A mark that isn't filled yet.
    Hollow "#5F6672",
    HollowFaint "#3A404A",
    Divider "#272B31",

    // What says something by its colour, always with a shape or a word beside it.
    Accent "#4A90E2",
    AccentHover "#5B9BE6",
    Amber "#F5A524",
    Red "#FF6369",

    White "#FFFFFF",
    Black "#000000",

    // Small drawings of windows and screens.
    ArtGlass "#0F1216",
    ArtBar "#1A1E25",
    ArtLineLit "#2E333B",
    ArtLine "#262B33",
    ArtWindow "#3A404A",
    ArtWindowAside "#30363F",
    ArtWindowEdge "#4A515C",
    ArtFloor "#0C0E11",
    ArtHere "#252A33",
    ArtNear "#2C323C",
    ArtFar "#20242B",
    ArtSlab "#1D2128",
    ArtSlabChosen "#2E333B",
    ArtSlabEdge "#14171C",
    ArtSlabChosenEdge "#1A1E24",
    /// The edge between two parts of an orb that stands aside.
    Tab "#AEB6C2",
    /// The cards that peep out under a stack, the nearer first.
    Peeps "#1A1E24",
    PeepsFar "#181B21",
    /// The orb's face in a picture of it.
    OrbFace "#12161C",

    // The Settings window.
    Window "#15181E",
    Side "#111419",
    Group "#1A1E24",
    Here "#1F242C",
}

impl Tone {
    pub fn rgba(self) -> [f32; 4] {
        parse_hex_color(self.design())
    }

    /// sRGB, blue first, as pictures have it.
    pub fn bgr(self) -> [u8; 3] {
        let part = |at: usize| self.design().get(at..at + 2).and_then(|hex| u8::from_str_radix(hex, 16).ok()).unwrap_or(0);
        [part(5), part(3), part(1)]
    }

    /// The same under the pointer.
    pub fn hovered(self) -> Self {
        match self {
            Self::Key => Self::KeyHover,
            Self::Round => Self::RoundHover,
            Self::Accent => Self::AccentHover,
            Self::Quiet | Self::QuietOver => Self::Text,
            _ => Self::PlateHover,
        }
    }
}

/// `tone` as a colour to draw with.
pub fn paint(tone: Tone) -> [f32; 4] {
    tone.rgba()
}

/// As it is written in markup.
impl fmt::Display for Tone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.design())
    }
}
