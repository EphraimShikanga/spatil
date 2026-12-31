//! How long to wait before the program that shows X11 apps is started again.

use std::time::{Duration, Instant};

const FIRST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(60);
/// One that ran for this long was fine.
const WAS_FINE: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
pub struct Crashes {
    in_a_row: u32,
    said_none_opens: bool,
}

impl Crashes {
    /// It ended by itself. Returns how long to wait, and whether to say so: each time it took windows
    /// with it, and else once in a row.
    pub fn add(&mut self, started: Instant, now: Instant, took_windows: bool) -> (Duration, bool) {
        if now.duration_since(started) >= WAS_FINE {
            self.forget();
        }
        let wait = FIRST.saturating_mul(1 << self.in_a_row.min(16)).min(LONGEST);
        self.in_a_row += 1;
        let says = took_windows || !self.said_none_opens;
        self.said_none_opens |= !took_windows;
        (wait, says)
    }

    /// Another program: what the last one did says nothing about it.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
#[path = "../tests/x11/crashes.rs"]
mod tests;
