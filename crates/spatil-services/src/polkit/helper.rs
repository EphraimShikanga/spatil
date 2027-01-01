//! The talk with polkit's own helper, the only program that hears the password.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::words::Line;
use crate::secret::Secret;

const SOCKET: &str = "/run/polkit/agent-helper.socket";
/// Where the distributions keep it, for a polkit before 127.
const PROGRAMS: [&str; 3] =
    ["/usr/lib/polkit-1/polkit-agent-helper-1", "/usr/libexec/polkit-agent-helper-1", "/usr/lib/policykit-1/polkit-agent-helper-1"];
/// A longer line isn't from the helper.
const LONGEST_LINE: u64 = 16 * 1024;

/// Starts a program. Spatil's own way of doing it is handed in, since it must mind signals this crate knows nothing of.
pub type Start = fn(&mut Command) -> io::Result<Child>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Helper {
    Socket(PathBuf),
    Program(PathBuf),
}

impl Helper {
    pub fn at(path: &Path) -> Self {
        let socket = std::fs::metadata(path).is_ok_and(|found| found.file_type().is_socket());
        if socket { Self::Socket(path.into()) } else { Self::Program(path.into()) }
    }

    pub fn find() -> Option<Self> {
        let here = |path: &str| Path::new(path).exists();
        std::iter::once(SOCKET).chain(PROGRAMS).find(|path| here(path)).map(|path| Self::at(Path::new(path)))
    }
}

enum End {
    Socket(UnixStream),
    /// A pid could be somebody else's by the time we end it: ended children are reaped at once while SIGCHLD is ignored.
    Program(OwnedFd),
}

fn pidfd(child: &Child) -> io::Result<OwnedFd> {
    // SAFETY: takes a pid and flags, and returns a new descriptor or -1.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id(), 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel just made it, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

/// One try at a password. Dropping it ends it.
pub struct Talk {
    to: Box<dyn Write + Send>,
    end: End,
}

impl Talk {
    /// `said` is called on a thread of its own, for every line. None means that it ended without saying right or wrong.
    pub fn start(helper: &Helper, start: Start, user: &str, cookie: &str, said: impl FnMut(Option<Line>) + Send + 'static) -> io::Result<Self> {
        let (mut to, from, end): (Box<dyn Write + Send>, Box<dyn Read + Send>, End) = match helper {
            Helper::Socket(path) => {
                let stream = UnixStream::connect(path)?;
                (Box::new(stream.try_clone()?), Box::new(stream.try_clone()?), End::Socket(stream))
            }
            Helper::Program(path) => {
                let mut child = start(Command::new(path).arg(user).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()))?;
                let (to, from) = (child.stdin.take(), child.stdout.take());
                let (Some(to), Some(from)) = (to, from) else { return Err(io::ErrorKind::BrokenPipe.into()) };
                (Box::new(to), Box::new(from), End::Program(pidfd(&child)?))
            }
        };
        // The socket's helper doesn't know whom it is for. The program is told on its command line.
        let hello = if matches!(end, End::Socket(_)) { format!("{user}\n{cookie}\n") } else { format!("{cookie}\n") };
        to.write_all(hello.as_bytes())?;
        to.flush()?;
        let talk = Self { to, end };
        std::thread::Builder::new().name("spatil-password".into()).spawn(move || listen(from, said))?;
        Ok(talk)
    }

    pub fn answer(&mut self, secret: Secret) -> io::Result<()> {
        secret.hand_over(&mut self.to)
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        match &self.end {
            End::Socket(stream) => {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            End::Program(child) => {
                // SAFETY: a signal by descriptor, which always means the child we started.
                unsafe { libc::syscall(libc::SYS_pidfd_send_signal, child.as_raw_fd(), libc::SIGTERM, std::ptr::null::<libc::siginfo_t>(), 0) };
            }
        }
    }
}

fn listen(from: impl Read, mut said: impl FnMut(Option<Line>)) {
    let mut from = BufReader::new(from);
    loop {
        let mut line = Vec::new();
        match from.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line) {
            Ok(read) if read > 0 && line.ends_with(b"\n") => {}
            _ => break,
        }
        let Some(line) = Line::read(String::from_utf8_lossy(&line).trim_end_matches('\n')) else {
            tracing::warn!("passwords: the helper said something unknown");
            break;
        };
        let over = matches!(line, Line::Right | Line::Wrong);
        said(Some(line));
        if over {
            return;
        }
    }
    said(None);
}

#[cfg(test)]
#[path = "../tests/polkit/helper.rs"]
mod tests;
