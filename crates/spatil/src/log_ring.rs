//! Logging: stdout as before, plus the last lines in memory for bug bundles.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

use tracing::{Level, Metadata};
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, fmt};

pub const CAPACITY: usize = 2000;

static RING: OnceLock<Mutex<Ring>> = OnceLock::new();

#[derive(Debug, Default)]
pub struct Ring {
    lines: VecDeque<String>,
    capacity: usize,
}

impl Ring {
    pub fn new(capacity: usize) -> Self {
        Self { lines: VecDeque::with_capacity(capacity.min(4096)), capacity }
    }

    pub fn push(&mut self, line: &str) {
        if self.lines.len() == self.capacity {
            self.lines.pop_front();
        }
        self.lines.push_back(line.to_string());
    }

    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.lines.iter().map(|l| l.len() + 1).sum());
        for line in &self.lines {
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}

fn ring() -> &'static Mutex<Ring> {
    RING.get_or_init(|| Mutex::new(Ring::new(CAPACITY)))
}

/// The ring's lines, oldest first.
pub fn contents() -> String {
    ring().lock().map(|r| r.text()).unwrap_or_default()
}

/// One event's formatted bytes; split into lines and pushed when the formatter drops it.
struct RingWriter(Vec<u8>);

impl Write for RingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for RingWriter {
    fn drop(&mut self) {
        let text = String::from_utf8_lossy(&self.0);
        if let Ok(mut ring) = ring().lock() {
            for line in text.lines().filter(|l| !l.is_empty()) {
                ring.push(line);
            }
        }
    }
}

/// Smithay names every key it handles in its finest lines. No log may hold them, whatever RUST_LOG
/// says: one of them could be a letter of a password.
fn names_no_keys(line: &Metadata<'_>) -> bool {
    *line.level() != Level::TRACE || !line.target().starts_with("smithay::input::keyboard")
}

/// `fmt::init()`'s output and RUST_LOG filtering, with every printed line also kept in the ring.
pub fn init() {
    tracing_subscriber::registry()
        .with(filter_fn(names_no_keys))
        .with(EnvFilter::from_default_env())
        .with(fmt::layer())
        .with(fmt::layer().with_ansi(false).with_writer(|| RingWriter(Vec::new())))
        .init();
}

#[cfg(test)]
#[path = "tests/log_ring.rs"]
mod tests;
