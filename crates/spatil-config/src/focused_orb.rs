/// What the orb is while windows fill its screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FocusedOrb {
    #[default]
    Rim,
    Clock,
}

impl FocusedOrb {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "rim" => Some(Self::Rim),
            "clock" => Some(Self::Clock),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rim => "rim",
            Self::Clock => "clock",
        }
    }
}
