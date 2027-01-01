//! The programs Spatil keeps running for the session (autostart, hooks, the locker), ended on exit.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// How long children get between SIGTERM and SIGKILL on exit.
pub const GRACE: Duration = Duration::from_secs(2);

/// One tracked child, for asking after it later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChildId(u64);

struct Tracked {
    id: ChildId,
    pid: i32,
    /// Spatil auto-reaps (SIGCHLD ignored), so a bare pid could be reused by an unrelated
    /// process; the pidfd always means this one.
    pidfd: OwnedFd,
    what: String,
}

#[derive(Default)]
pub struct Children {
    tracked: Vec<Tracked>,
    next_id: u64,
}

/// Gives a tracked child its own process group, so ending it also ends what `sh -c` started.
pub fn own_group(cmd: &mut Command) -> &mut Command {
    cmd.process_group(0)
}

fn pidfd_open(pid: i32) -> std::io::Result<OwnedFd> {
    // SAFETY: pidfd_open takes a pid and flags and returns a new fd or -1.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the kernel just returned this fd, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

/// Ends a program that isn't ours, at once: one that is frozen hears nothing gentler.
pub fn end_process(pid: i32) -> std::io::Result<()> {
    let pidfd = pidfd_open(pid)?;
    // SAFETY: a signal through a descriptor, which means the process that had the number just now.
    let sent = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, pidfd.as_raw_fd(), libc::SIGKILL, std::ptr::null::<libc::siginfo_t>(), 0) };
    if sent < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

/// A pidfd polls readable once its process has exited.
fn exited(pidfd: &OwnedFd) -> bool {
    let mut poll = libc::pollfd { fd: pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd, no wait.
    let ready = unsafe { libc::poll(&mut poll, 1, 0) };
    ready > 0
}

fn signal_group(pid: i32, signal: i32) {
    // SAFETY: kill with a negative pid signals that process group; the caller has just
    // checked through the pidfd that the leader is alive, so the group number is still its.
    unsafe {
        libc::kill(-pid, signal);
    }
}

impl Children {
    /// None if it is gone already.
    pub fn track(&mut self, child: &Child, what: &str) -> Option<ChildId> {
        self.prune();
        let pid = child.id() as i32;
        match pidfd_open(pid) {
            Ok(pidfd) => {
                let id = ChildId(self.next_id);
                self.next_id += 1;
                self.tracked.push(Tracked { id, pid, pidfd, what: what.to_string() });
                Some(id)
            }
            Err(err) => {
                tracing::debug!("not tracking {what:?} (pid {pid}): {err}");
                None
            }
        }
    }

    /// Reads as ready once it has ended.
    pub fn end_of(&self, id: ChildId) -> Option<OwnedFd> {
        self.tracked.iter().find(|t| t.id == id)?.pidfd.try_clone().ok()
    }

    pub fn is_running(&self, id: ChildId) -> bool {
        self.tracked.iter().any(|t| t.id == id && !exited(&t.pidfd))
    }

    /// Ends one child and all it started, at once.
    pub fn kill(&mut self, id: ChildId) {
        self.prune();
        if let Some(t) = self.tracked.iter().find(|t| t.id == id) {
            signal_group(t.pid, libc::SIGKILL);
        }
    }

    pub fn prune(&mut self) {
        self.tracked.retain(|t| !exited(&t.pidfd));
    }

    pub fn len(&mut self) -> usize {
        self.prune();
        self.tracked.len()
    }

    pub fn is_empty(&mut self) -> bool {
        self.len() == 0
    }

    pub fn pids(&mut self) -> Vec<i32> {
        self.prune();
        self.tracked.iter().map(|t| t.pid).collect()
    }

    /// SIGTERM to every live child's group, up to `grace` for them to go, then SIGKILL.
    pub fn terminate(&mut self, grace: Duration) {
        self.prune();
        if self.tracked.is_empty() {
            return;
        }
        let names: Vec<&str> = self.tracked.iter().map(|t| t.what.as_str()).collect();
        tracing::info!("ending {} session children: {}", names.len(), names.join(", "));
        for t in &self.tracked {
            signal_group(t.pid, libc::SIGTERM);
        }
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            self.prune();
            if self.tracked.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.prune();
        for t in &self.tracked {
            tracing::warn!("{:?} (pid {}) ignored SIGTERM for {grace:?}; killing it", t.what, t.pid);
            signal_group(t.pid, libc::SIGKILL);
        }
        self.tracked.clear();
    }
}

#[cfg(test)]
#[path = "tests/children.rs"]
mod tests;
