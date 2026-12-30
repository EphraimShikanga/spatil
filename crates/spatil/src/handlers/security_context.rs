//! wp_security_context_v1: a sandbox marks its apps, and they are not shown the powerful protocols.

use std::sync::Arc;

use smithay::delegate_security_context;
use smithay::wayland::security_context::{SecurityContext, SecurityContextHandler, SecurityContextListenerSource};

use crate::state::SpatilState;
use crate::state::client::ClientState;

impl SecurityContextHandler for SpatilState {
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        tracing::info!("a sandbox opened a door for {}", context.app_id.as_deref().unwrap_or("an app without a name"));
        let added = self.loop_handle.insert_source(source, move |stream, _, state: &mut SpatilState| {
            let client = ClientState { sandbox: Some(context.clone()), ..ClientState::default() };
            if let Err(err) = state.display_handle.insert_client(stream, Arc::new(client)) {
                tracing::warn!("cannot add a sandboxed client: {err}");
            }
        });
        if let Err(err) = added {
            tracing::warn!("cannot listen for a sandbox's clients: {err}");
        }
    }
}

delegate_security_context!(SpatilState);
