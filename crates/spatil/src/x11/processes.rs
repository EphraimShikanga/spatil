//! Which process is behind an X11 app's name: only the X server knows.

use std::error::Error;

use x11rb::connection::Connection;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct X11App {
    pub name: String,
    pub process: u32,
}

/// Every app with a window. Blocks for as long as the X server likes.
pub fn apps(display: &str) -> Result<Vec<X11App>, Box<dyn Error + Send + Sync>> {
    let (x, screen) = x11rb::connect(Some(display))?;
    let mut apps: Vec<X11App> = Vec::new();
    for window in x.query_tree(x.setup().roots[screen].root)?.reply()?.children {
        // It may close while it is asked about.
        let Ok(Some(app)) = app_of(&x, window) else { continue };
        if !apps.contains(&app) {
            apps.push(app);
        }
    }
    Ok(apps)
}

fn app_of(x: &RustConnection, window: Window) -> Result<Option<X11App>, Box<dyn Error + Send + Sync>> {
    let class = x.get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)?.reply()?.value;
    let Some(name) = class_name(&class) else { return Ok(None) };
    let who = x.res_query_client_ids(&[ClientIdSpec { client: window, mask: ClientIdMask::LOCAL_CLIENT_PID }])?.reply()?;
    let process = who.ids.iter().find_map(|id| id.value.first().copied()).filter(|pid| *pid > 0);
    Ok(process.map(|process| X11App { name, process }))
}

/// The second of the two names: what its window is called in Wayland.
fn class_name(property: &[u8]) -> Option<String> {
    let class = property.split(|byte| *byte == 0).nth(1)?;
    (!class.is_empty()).then(|| String::from_utf8_lossy(class).into_owned())
}

/// The process of the app called `name`. None if there are several: a guess could be another window's.
pub fn process_called(apps: &[X11App], name: &str, alive: impl Fn(u32) -> bool) -> Option<u32> {
    let mut called = apps.iter().filter(|app| app.name == name && alive(app.process));
    let app = called.next()?;
    called.next().is_none().then_some(app.process)
}

#[cfg(test)]
#[path = "../tests/x11/processes.rs"]
mod tests;
