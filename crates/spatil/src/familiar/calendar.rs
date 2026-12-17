//! The calendar providers behind the Calendar panel, and opening an event's link.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::calendar_model::{self, CalendarLive};

use crate::state::SpatilState;

/// Starts every calendar provider; their updates merge into `state.calendar`.
pub fn init_calendar(loop_handle: &LoopHandle<'static, SpatilState>) -> CalendarLive {
    let (tx, rx) = channel();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(update) = event {
            state.calendar.model.apply(update);
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the calendar event source: {err}");
        return CalendarLive::default();
    }
    let (providers, model) = calendar_model::spawn_all(tx);
    CalendarLive::new(model, providers)
}

/// xdg-open, detached: null stdio and never waited on.
pub fn open_link(link: &str) {
    let mut cmd = Command::new("xdg-open");
    cmd.arg(link).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    crate::familiar::launch::apply_child_env(&mut cmd);
    // SAFETY: only async-signal-safe libc::signal runs between fork and exec. Spatil ignores
    // SIGCHLD, which xdg-open's own children would inherit and then fail to wait on.
    unsafe {
        cmd.pre_exec(|| {
            libc::signal(libc::SIGCHLD, libc::SIG_DFL);
            Ok(())
        });
    }
    if let Err(err) = cmd.spawn() {
        tracing::warn!("calendar: could not run xdg-open: {err}");
    }
}
