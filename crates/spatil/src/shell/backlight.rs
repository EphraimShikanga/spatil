use std::time::Duration;

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use spatil_services::backlight::{Backlight, Level};

use crate::state::SpatilState;

const READ_EVERY: Duration = Duration::from_secs(1);

pub fn init_backlight(loop_handle: &LoopHandle<'static, SpatilState>, backlight: &mut Backlight) {
    let (tx, rx) = channel::<Level>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(level) = event
            && state.backlight.as_mut().is_some_and(|backlight| backlight.apply(level))
        {
            state.wake("brightness");
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the backlight event source: {err}");
        return;
    }
    backlight.start(tx);
}

impl SpatilState {
    /// Card open: read the level now, then every second while the card stays open.
    pub fn on_card_opened(&mut self) {
        if self.shell.sampled {
            return;
        }
        let Some(backlight) = self.backlight.as_mut().filter(|b| b.is_live()) else { return };
        backlight.request_read();
        if backlight.polling {
            return;
        }
        let timer = Timer::from_duration(READ_EVERY);
        let inserted = self.loop_handle.insert_source(timer, |_, _, state: &mut SpatilState| {
            let open = state.shell.orb_expanded();
            let Some(backlight) = state.backlight.as_mut() else { return TimeoutAction::Drop };
            if open {
                backlight.request_read();
                TimeoutAction::ToDuration(READ_EVERY)
            } else {
                backlight.polling = false;
                TimeoutAction::Drop
            }
        });
        match inserted {
            Ok(_) => backlight.polling = true,
            Err(err) => tracing::warn!("could not start the backlight read timer: {err}"),
        }
    }
}
