use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SceneMode {
    #[default]
    Strata,
    Aether,
}

impl FromStr for SceneMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "strata" => Ok(Self::Strata),
            "aether" => Ok(Self::Aether),
            _ => Err(()),
        }
    }
}

impl SceneMode {
    pub fn from_config(s: &str) -> Self {
        s.parse().unwrap_or_else(|()| {
            tracing::warn!("unknown scene mode {s:?}; defaulting to strata");
            Self::Strata
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strata => "strata",
            Self::Aether => "aether",
        }
    }
}
