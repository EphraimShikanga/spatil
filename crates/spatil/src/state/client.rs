use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::wayland::compositor::CompositorClientState;
use smithay::wayland::security_context::SecurityContext;

#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    /// The sandbox it runs in.
    pub sandbox: Option<SecurityContext>,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

/// Not in a sandbox, so it may see the protocols that reach past an app's own windows.
pub fn trusted(client: &Client) -> bool {
    client.get_data::<ClientState>().is_some_and(|state| state.sandbox.is_none())
}
