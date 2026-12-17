/// The screen corner Familiar's orb lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    /// Dial angle (clockwise from twelve) pointing from this corner into the screen.
    pub fn facing(self) -> f32 {
        let eighth = std::f32::consts::FRAC_PI_4;
        match self {
            Self::TopLeft => 3.0 * eighth,
            Self::TopRight => 5.0 * eighth,
            Self::BottomRight => 7.0 * eighth,
            Self::BottomLeft => eighth,
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "top_left" | "topleft" => Some(Self::TopLeft),
            "top_right" | "topright" => Some(Self::TopRight),
            "bottom_left" | "bottomleft" => Some(Self::BottomLeft),
            "bottom_right" | "bottomright" => Some(Self::BottomRight),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::TopRight => "top_right",
            Self::BottomLeft => "bottom_left",
            Self::BottomRight => "bottom_right",
        }
    }
}
