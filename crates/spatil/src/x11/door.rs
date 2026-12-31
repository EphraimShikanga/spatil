//! An X display number of our own: its lock file and the two sockets apps knock on.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::fd::{AsRawFd, BorrowedFd, AsFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// X servers past this are never seen in practice, and a search has to end.
const NUMBERS: std::ops::Range<u32> = 0..64;

pub struct Door {
    number: u32,
    listeners: [UnixListener; 2],
    _socket: Ours,
    _lock: Ours,
}

/// A file this process made. It goes when this does.
struct Ours(PathBuf);

impl Drop for Ours {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Door {
    /// The first free number. `tmp` is `/tmp`, but for tests.
    pub fn open(tmp: &Path) -> io::Result<Self> {
        let sockets = tmp.join(".X11-unix");
        prepare(tmp, &sockets)?;
        let mut last = None;
        for number in NUMBERS {
            match Self::take(tmp, &sockets, number) {
                Ok(door) => return Ok(door),
                Err(err) => last = Some(err),
            }
        }
        let why = last.map(|err| err.to_string()).unwrap_or_default();
        Err(io::Error::new(ErrorKind::AddrInUse, format!("no X display number is free ({why})")))
    }

    fn take(tmp: &Path, sockets: &Path, number: u32) -> io::Result<Self> {
        let path = sockets.join(format!("X{number}"));
        // First, because only one process can have it and it goes with that process: whoever holds it may
        // clear what a crash left at this number.
        let unnamed = UnixListener::bind_addr(&SocketAddr::from_abstract_name(path.as_os_str().as_encoded_bytes())?)?;
        let lock = tmp.join(format!(".X{number}-lock"));
        if is_locked(&lock)? {
            return Err(ErrorKind::AddrInUse.into());
        }
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o444).open(&lock)?;
        let lock = Ours(lock);
        writeln!(file, "{:>10}", std::process::id())?;
        if path.symlink_metadata().is_ok() {
            if UnixStream::connect(&path).is_ok() {
                return Err(ErrorKind::AddrInUse.into());
            }
            fs::remove_file(&path)?;
        }
        let named = UnixListener::bind(&path)?;
        let socket = Ours(path);
        Ok(Self { number, listeners: [unnamed, named], _socket: socket, _lock: lock })
    }

    pub fn display(&self) -> String {
        format!(":{}", self.number)
    }

    pub fn fds(&self) -> [BorrowedFd<'_>; 2] {
        [self.listeners[0].as_fd(), self.listeners[1].as_fd()]
    }

    /// Turns away everyone who waits, and says which processes they were.
    pub fn turn_away(&self) -> Vec<u32> {
        let mut who = Vec::new();
        for listener in &self.listeners {
            // An X server shares this socket's flags with us, so they go back.
            if listener.set_nonblocking(true).is_ok() {
                who.extend(std::iter::from_fn(|| listener.accept().ok()).filter_map(|(stream, _)| process_of(&stream)));
                let _ = listener.set_nonblocking(false);
            }
        }
        who
    }
}

fn process_of(stream: &UnixStream) -> Option<u32> {
    let mut who = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `who` and `size` describe one ucred, and outlive the call.
    let got = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut who).cast(), &mut size) };
    (got == 0).then_some(who.pid).and_then(|pid| u32::try_from(pid).ok()).filter(|pid| *pid > 0)
}

/// Whether somebody alive holds the lock. One whose process is gone is removed.
fn is_locked(lock: &Path) -> io::Result<bool> {
    let text = match fs::read_to_string(lock) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        // Not ours to read, so not ours to judge.
        Err(_) => return Ok(true),
    };
    if holder(&text).is_none_or(is_alive) {
        return Ok(true);
    }
    fs::remove_file(lock)?;
    Ok(false)
}

fn holder(text: &str) -> Option<i32> {
    text.trim().parse().ok().filter(|pid| *pid > 0)
}

fn is_alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks.
    unsafe { libc::kill(pid, 0) == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH) }
}

/// The folder of the sockets: anyone may add to it, and nobody may remove what is another's.
fn prepare(tmp: &Path, sockets: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o1777).create(sockets) {
        // The umask took some of it away.
        Ok(()) => return fs::set_permissions(sockets, fs::Permissions::from_mode(0o1777)),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    let (folder, tmp) = (sockets.symlink_metadata()?, tmp.metadata()?);
    // SAFETY: getuid can't fail.
    let trusted = [tmp.uid(), unsafe { libc::getuid() }].contains(&folder.uid());
    if !folder.is_dir() || !trusted || folder.mode() & 0o1000 == 0 {
        return Err(io::Error::new(ErrorKind::PermissionDenied, format!("{} belongs to someone else or isn't safe to use", sockets.display())));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/x11/door.rs"]
mod tests;
