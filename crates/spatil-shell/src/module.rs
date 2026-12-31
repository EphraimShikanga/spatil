//! The parts of the control centre that stand for a system service or a tray item.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleId {
    Network,
    Bluetooth,
    Battery,
    Audio,
    Tray(String),
    /// The orb itself, as a tooltip target while something keeps the screen awake.
    Orb,
}

impl ModuleId {
    pub fn key(&self) -> String {
        match self {
            Self::Network => "network".to_string(),
            Self::Bluetooth => "bluetooth".to_string(),
            Self::Battery => "battery".to_string(),
            Self::Audio => "audio".to_string(),
            Self::Tray(key) => format!("tray:{key}"),
            Self::Orb => "orb".to_string(),
        }
    }

    pub fn rank(&self) -> u8 {
        match self {
            Self::Network => 0,
            Self::Bluetooth => 1,
            Self::Audio => 2,
            Self::Battery => 3,
            Self::Tray(_) => 4,
            Self::Orb => 5,
        }
    }
}

#[cfg(test)]
#[path = "tests/module.rs"]
mod tests;
