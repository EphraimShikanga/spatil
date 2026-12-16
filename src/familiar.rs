pub mod agent;
pub mod audio;
pub mod banner;
pub mod bluetooth;
pub mod card;
pub mod control;
pub mod crown;
pub mod launch;
pub mod level;
pub mod module;
pub mod night_light;
pub mod notify;
pub mod orb;
pub mod overview;
pub mod panels;
pub mod privacy;
pub mod sample;
pub mod services;
pub mod session;
pub mod tooltip;
pub mod tray;
pub mod wifi_panel;

use tray::TrayPixmap;

pub const SYMBOLIC_TINT: [u8; 3] = [0xDC, 0xE3, 0xEC];

pub fn icon_source(name: &str) -> Option<TrayPixmap> {
    let path = crate::services::tray::icon::resolve(name, None)?;
    let mut pixmap = crate::services::tray::icon::decode(&path)?;
    if crate::services::tray::icon::is_symbolic(&path) {
        crate::services::tray::icon::tint(&mut pixmap, SYMBOLIC_TINT);
    }
    Some(pixmap)
}
