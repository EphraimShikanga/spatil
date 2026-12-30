//! `spatil pick-share`: asks the running Spatil what an app may see, for the portal's backend.

use std::collections::HashSet;
use std::io::{IsTerminal, Read};
use std::os::fd::AsRawFd;
use std::time::Duration;

use spatil_ipc::{SpatilCommand, SpatilEvent, socket_path};

/// How often the portal is asked whether the app still wants an answer.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const REQUESTS: &str = "/org/freedesktop/portal/desktop/request";

/// Prints the chosen line, one of those on stdin if there are any. Prints nothing: no.
pub fn run() -> i32 {
    let mut lines = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().read_to_string(&mut lines);
    }
    let lines = lines.lines().filter(|line| !line.trim().is_empty()).map(str::to_string).collect();
    std::thread::spawn(leave_with_the_app);
    match ask(lines) {
        Ok(Some(line)) => {
            println!("{line}");
            0
        }
        Ok(None) => 0,
        Err(err) => {
            eprintln!("spatil pick-share: {err}");
            1
        }
    }
}

fn ask(lines: Vec<String>) -> std::io::Result<Option<String>> {
    use std::io::{Error, Write};
    // The socket has the name of the display, which is all the backend knows of this Spatil.
    let display = std::env::var("WAYLAND_DISPLAY").or_else(|_| std::env::var("SPATIL_SOCKET"));
    let display = display.map_err(|_| Error::other("no WAYLAND_DISPLAY: which Spatil?"))?;
    let mut stream = std::os::unix::net::UnixStream::connect(socket_path(&display))?;
    let mut line = serde_json::to_vec(&SpatilCommand { lines, ..SpatilCommand::new("pick_share") })?;
    line.push(b'\n');
    stream.write_all(&line)?;

    let mut answer = Vec::new();
    loop {
        let fd = |fd: i32, events: i16| libc::pollfd { fd, events, revents: 0 };
        // Stdout only reports that nobody reads it any more: the backend has ended.
        let mut fds = [fd(stream.as_raw_fd(), libc::POLLIN), fd(std::io::stdout().as_raw_fd(), 0)];
        // SAFETY: `fds` is an array of two, and lives through the call.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            let err = Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if fds[1].revents & (libc::POLLERR | libc::POLLHUP) != 0 {
            return Ok(None);
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk)? {
            0 => return Ok(None),
            n => answer.extend_from_slice(&chunk[..n]),
        }
        while let Some(end) = answer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = answer.drain(..=end).collect();
            if let Ok(event) = serde_json::from_slice::<SpatilEvent>(&line)
                && event.event == "share_picked"
            {
                return Ok(event.data.and_then(|data| data["line"].as_str().map(str::to_string)));
            }
        }
    }
}

/// Ends this program once the app has given up. The backend can't: it hears nothing while it waits
/// for us. An app's question is an object of the portal's, and is gone when the app is.
fn leave_with_the_app() {
    let Ok(bus) = zbus::blocking::Connection::session() else { return };
    // Asking it anything would start it.
    let running = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &PORTAL);
    if !running.is_ok_and(|reply| reply.body().deserialize::<bool>().unwrap_or(false)) {
        return;
    }
    let Some(mut asked) = requests(&bus).filter(|asked| !asked.is_empty()) else { return };
    loop {
        std::thread::sleep(LOOK_EVERY);
        // No answer from the portal: it has ended too, or it is slow. Wait for ours.
        let Some(now) = requests(&bus) else { continue };
        asked.retain(|request| now.contains(request));
        if asked.is_empty() {
            std::process::exit(0);
        }
    }
}

/// Every question apps have put to the portal, as `app/token`.
fn requests(bus: &zbus::blocking::Connection) -> Option<HashSet<String>> {
    let children = |path: &str| -> Option<Vec<String>> {
        let reply = bus.call_method(Some(PORTAL), path, Some("org.freedesktop.DBus.Introspectable"), "Introspect", &()).ok()?;
        Some(child_nodes(&reply.body().deserialize::<String>().ok()?))
    };
    let mut all = HashSet::new();
    for app in children(REQUESTS)? {
        for token in children(&format!("{REQUESTS}/{app}")).unwrap_or_default() {
            all.insert(format!("{app}/{token}"));
        }
    }
    Some(all)
}

/// The names of the `<node name="…">`s of an object's description.
fn child_nodes(xml: &str) -> Vec<String> {
    let nodes = xml.split("<node").skip(1).filter_map(|node| node.split('>').next());
    let names = nodes.filter_map(|node| {
        let name = node.split("name=").nth(1)?;
        let quote = name.chars().next()?;
        name[1..].split(quote).next().map(str::to_string)
    });
    names.collect()
}

#[cfg(test)]
#[path = "tests/pick_share.rs"]
mod tests;
