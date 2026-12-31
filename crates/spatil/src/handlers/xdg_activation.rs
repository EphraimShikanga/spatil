use std::time::Duration;

use smithay::delegate_xdg_activation;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};

use crate::state::SpatilState;
use crate::state::asked::{FromYou, LAUNCH_LIFETIME, Launched};

// Long enough for a single-instance app to hand a relaunch to its running copy,
// short enough that a stale token cannot steal focus later.
const TOKEN_LIFETIME: Duration = Duration::from_secs(10);

impl XdgActivationHandler for SpatilState {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        if self.token_is_from_you(&data) {
            data.user_data.insert_if_missing_threadsafe(|| FromYou);
        }
        true
    }

    fn request_activation(
        &mut self,
        _token: XdgActivationToken,
        token_data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.wake("a window");
        if self.session_locked() {
            tracing::debug!("ignoring an activation request while the session is locked");
            return;
        }
        let launched = token_data.user_data.get::<Launched>();
        let lifetime = if launched.is_some() { LAUNCH_LIFETIME } else { TOKEN_LIFETIME };
        if token_data.timestamp.elapsed() > lifetime {
            tracing::debug!("ignoring stale activation token for {:?}", surface.id());
            return;
        }
        let Some(entity) = self.entity_for_surface(&surface.id()) else {
            return;
        };
        // A token with no client is Spatil's own, made when you started or picked something.
        let asked = token_data.client_id.is_none() || token_data.user_data.get::<FromYou>().is_some();
        self.window_asks_for_you(entity, asked, launched.and_then(|launched| launched.pick));
    }
}

delegate_xdg_activation!(SpatilState);
