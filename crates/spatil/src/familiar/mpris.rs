use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::mpris::{self, MprisRequest, NowPlaying};

use crate::state::SpatilState;

pub fn init_mpris(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<std::sync::mpsc::Sender<MprisRequest>> {
    let (tx, rx) = channel::<Option<NowPlaying>>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(now) = event {
            state.set_now_playing(now);
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the MPRIS event source: {err}");
        return None;
    }
    mpris::spawn(tx)
}
