//! The system modules and tray items behind the control centre, with their icons.

use std::sync::Arc;

use spatil_services::tray::TrayPixmap;

pub use spatil_familiar::module::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleAction {
    Activate,
    Secondary,
    Context,
    ScrollUp,
    ScrollDown,
}

#[derive(Debug, Clone)]
pub struct ModuleState {
    pub id: ModuleId,
    pub icon: Option<Arc<TrayPixmap>>,
    pub level: Option<f32>,
    pub active: bool,
    pub urgent: bool,
    pub label: String,
    pub tooltip: String,
    /// The control-centre tile's heading and one-line state, e.g. "Wi-Fi" / "Harbour · 52%".
    pub title: String,
    pub detail: String,
}

impl ModuleState {
    pub fn new(id: ModuleId) -> Self {
        Self {
            id,
            icon: None,
            level: None,
            active: true,
            urgent: false,
            label: String::new(),
            tooltip: String::new(),
            title: String::new(),
            detail: String::new(),
        }
    }

    pub fn drawable(&self) -> bool {
        self.icon.is_some()
    }
}

pub fn order(modules: &mut [ModuleState]) {
    modules.sort_by(|a, b| {
        a.id.rank()
            .cmp(&b.id.rank())
            .then_with(|| a.id.key().cmp(&b.id.key()))
    });
}

#[cfg(test)]
#[path = "../tests/familiar/module.rs"]
mod tests;
