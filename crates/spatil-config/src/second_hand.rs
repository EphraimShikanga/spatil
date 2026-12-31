/// How the clock on the orb shows the seconds while you are idle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SecondHand {
    #[default]
    Ticks,
    Sweeps,
}

impl SecondHand {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "ticks" => Some(Self::Ticks),
            "sweeps" => Some(Self::Sweeps),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ticks => "ticks",
            Self::Sweeps => "sweeps",
        }
    }
}
