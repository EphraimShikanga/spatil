mod commands;

use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use spatil_ipc::{SpatilCommand, SpatilEvent, socket_path};

use crate::state::SpatilState;

/// Reject an unterminated command line longer than this, bounding the buffer.
const MAX_COMMAND_SIZE: usize = 64 * 1024;

/// A connected script.
pub struct IpcClient {
    pub id: u64,
    stream: UnixStream,
    /// It waits for the answer to its question, and for nothing else.
    pub asks: bool,
}

impl IpcClient {
    /// False: it is gone.
    fn write(&mut self, line: &[u8]) -> bool {
        self.stream.write_all(line).inspect_err(|err| tracing::debug!("dropping IPC client after write error: {err}")).is_ok()
    }
}

fn line_of(event: &SpatilEvent) -> Option<Vec<u8>> {
    let mut line = serde_json::to_vec(event).inspect_err(|err| tracing::warn!("failed to serialize IPC event: {err}")).ok()?;
    line.push(b'\n');
    Some(line)
}

/// Binds the control socket (0600, owner-only) and registers it — plus every
/// accepted connection — with `calloop`. A stale socket from a prior run is
/// removed first.
pub fn init_ipc(
    loop_handle: &LoopHandle<'static, SpatilState>,
    socket_name: &str,
) -> std::io::Result<PathBuf> {
    let path = socket_path(socket_name);
    if std::env::var_os("XDG_RUNTIME_DIR").is_none_or(|dir| dir.is_empty()) {
        tracing::warn!("XDG_RUNTIME_DIR unset; using /tmp for the IPC socket (less secure)");
    }
    std::fs::remove_file(&path).ok();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let listener = UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    tracing::info!("IPC control socket listening at {}", path.display());

    let source = Generic::new(listener, Interest::READ, Mode::Level);
    loop_handle
        .insert_source(source, |_, listener, state| {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => accept_ipc_client(state, stream),
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    // A transient accept error must never tear down the compositor.
                    Err(err) => {
                        tracing::warn!("IPC accept error: {err}");
                        break;
                    }
                }
            }
            Ok(PostAction::Continue)
        })
        .map_err(|err| std::io::Error::other(format!("failed to insert IPC source: {err}")))?;

    Ok(path)
}

/// Registers an accepted connection as its own `calloop` source. The read buffer
/// lives in the callback (calloop's `NoIoDrop` only lends a shared ref); a
/// write-side clone goes into `state.ipc_clients` for broadcasts.
fn accept_ipc_client(state: &mut SpatilState, stream: UnixStream) {
    if let Err(err) = stream.set_nonblocking(true) {
        tracing::warn!("IPC: set_nonblocking failed: {err}");
        return;
    }
    match stream.try_clone() {
        Ok(stream) => {
            state.ipc_next += 1;
            state.ipc_clients.push(IpcClient { id: state.ipc_next, stream, asks: false });
        }
        Err(err) => {
            tracing::warn!("IPC: failed to clone client stream: {err}");
            return;
        }
    }

    let id = state.ipc_next;
    let mut buffer: Vec<u8> = Vec::with_capacity(256);
    let source = Generic::new(stream, Interest::READ, Mode::Level);
    let registered = state.loop_handle.insert_source(source, move |_, stream, state| {
        let action = state.pump_ipc_client(stream, id, &mut buffer);
        if matches!(action, PostAction::Remove) {
            state.ipc_client_gone(id);
        }
        Ok(action)
    });
    if let Err(err) = registered {
        tracing::warn!("IPC: failed to register client connection: {err}");
    }
}

/// A question changes nothing, so it must not wake the screen it asks about.
fn only_asks(command: &str) -> bool {
    command.ends_with("_state") || matches!(command, "frame_stats" | "frame_stats_reset" | "outputs" | "input_devices" | "idle_status" | "alerts" | "child_env")
}

impl SpatilState {
    /// Writes an event to every connected script, dropping any whose write fails.
    pub fn broadcast_event(&mut self, event: &SpatilEvent) {
        if self.ipc_clients.is_empty() {
            return;
        }
        let Some(line) = line_of(event) else { return };
        self.ipc_clients.retain_mut(|client| client.asks || client.write(&line));
    }

    /// Answers one connection only.
    pub(crate) fn tell_ipc_client(&mut self, id: u64, event: &SpatilEvent) {
        let Some(line) = line_of(event) else { return };
        self.ipc_clients.retain_mut(|client| client.id != id || client.write(&line));
    }

    fn ipc_client_gone(&mut self, id: u64) {
        self.wake("a script left");
        self.ipc_clients.retain(|client| client.id != id);
        self.asker_gone(id);
    }

    /// Drains a client stream, applying each complete command line. `buffer`
    /// carries a partial trailing line between wakeups.
    fn pump_ipc_client(&mut self, mut stream: &UnixStream, id: u64, buffer: &mut Vec<u8>) -> PostAction {
        let mut chunk = [0u8; 4096];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => return PostAction::Remove,
                Ok(n) => {
                    buffer.extend_from_slice(&chunk[..n]);
                    if buffer.len() > MAX_COMMAND_SIZE {
                        tracing::warn!("IPC command line too large; dropping client");
                        return PostAction::Remove;
                    }
                    while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                        let line: Vec<u8> = buffer.drain(..=pos).collect();
                        self.process_ipc_line(id, &line[..line.len() - 1]);
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => return PostAction::Continue,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => {
                    tracing::debug!("IPC client read error, dropping: {err}");
                    return PostAction::Remove;
                }
            }
        }
    }

    fn process_ipc_line(&mut self, id: u64, line: &[u8]) {
        if line.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        match serde_json::from_slice::<SpatilCommand>(line) {
            Ok(cmd) if cmd.command == "pick_share" => {
                if let Some(client) = self.ipc_clients.iter_mut().find(|client| client.id == id) {
                    client.asks = true;
                }
                self.ask_to_share(id, cmd.lines);
            }
            Ok(cmd) => {
                if !only_asks(&cmd.command) {
                    self.wake("a script");
                }
                self.apply_ipc_command(cmd);
            }
            Err(err) => tracing::warn!("ignoring malformed IPC command: {err}"),
        }
    }
}
