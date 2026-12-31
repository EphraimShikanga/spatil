//! What is playing: MPRIS into the crown, and the crown's and media keys' requests back.

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::mpris::{self, MprisRequest, NowPlaying};
use spatil_services::tray::TrayPixmap;

use crate::state::SpatilState;

pub fn init_mpris(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<std::sync::mpsc::Sender<MprisRequest>> {
    let (tx, rx) = channel::<Option<NowPlaying>>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        state.wake("what is playing");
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

impl SpatilState {
    pub fn set_now_playing(&mut self, now: Option<NowPlaying>) {
        // The design fixture shows nothing playing, whatever the session bus says.
        let now = now.filter(|_| !self.shell.sampled);
        let url = now.as_ref().map(|n| n.track.art_url.clone()).filter(|u| !u.is_empty());
        if url != self.art_url {
            let art = url.as_deref().and_then(mpris::load_art);
            self.set_crown_art(art.as_ref());
            self.art_url = url;
        }
        self.now_playing = now;
    }

    pub fn set_crown_art(&mut self, art: Option<&TrayPixmap>) {
        self.shell.crown.has_art = art.is_some();
        self.wgpu_state.set_orb_art(art);
    }

    pub fn mpris_request(&self, make: impl FnOnce(String) -> MprisRequest) {
        let (Some(now), Some(requests)) = (&self.now_playing, &self.mpris_requests) else {
            return;
        };
        let _ = requests.send(make(now.bus.clone()));
    }

    /// A media key: the request to the crown's player, and the strip drawn out briefly.
    pub fn media_key(&mut self, command: spatil_config::MediaCommand) {
        use spatil_config::MediaCommand::*;
        self.mpris_request(match command {
            PlayPause => MprisRequest::PlayPause,
            Play => MprisRequest::Play,
            Pause => MprisRequest::Pause,
            Next => MprisRequest::Next,
            Previous => MprisRequest::Previous,
            Stop => MprisRequest::Stop,
        });
        self.shell_do(|f| f.flash_crown());
    }
}
