pub mod agent;
pub mod audio;
pub mod backlight;
pub mod banner;
pub mod bluetooth;
pub mod bluez;
pub mod calendar_model;
pub mod canvas;
pub mod card;
pub mod control;
pub mod crown;
pub mod css3d;
pub mod demo;
pub mod hudlog;
pub mod icons;
pub mod launch;
pub mod level;
pub mod logind;
pub mod menu;
pub mod module;
pub mod motion;
pub mod mpris;
pub mod network;
pub mod night_light;
pub mod nm;
pub mod notifications;
pub mod notify;
pub mod notify_model;
pub mod overview;
pub mod panels;
pub mod pipewire;
pub mod privacy;
pub mod running;
pub mod session;
pub mod power;
pub mod power_profiles;
pub mod services;
pub mod orb;
pub mod snapshot;
pub mod tooltip;
pub mod tray;
pub mod wifi_panel;
pub mod widgets;

use tray::TrayPixmap;

pub const SYMBOLIC_TINT: [u8; 3] = [0xDC, 0xE3, 0xEC];

pub fn icon_source(name: &str) -> Option<TrayPixmap> {
    let path = tray::icon::resolve(name, None)?;
    let mut pixmap = tray::icon::decode(&path)?;
    if tray::icon::is_symbolic(&path) {
        tray::icon::tint(&mut pixmap, SYMBOLIC_TINT);
    }
    Some(pixmap)
}
