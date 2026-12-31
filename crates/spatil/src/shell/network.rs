use std::sync::Arc;

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::network::{self, NetworkStatus, NetworkUpdate};
use spatil_services::tray::TrayPixmap;

use crate::shell::module::{ModuleId, ModuleState};
use crate::state::SpatilState;

pub fn init_network(loop_handle: &LoopHandle<'static, SpatilState>) {
    let (tx, rx) = channel::<NetworkUpdate>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        state.wake("the network");
        if let Event::Msg((status, icon)) = event {
            state.network = Some(module(&status, icon));
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the network event source: {err}");
        return;
    }
    network::spawn(tx);
}

fn module(status: &NetworkStatus, icon: Option<TrayPixmap>) -> ModuleState {
    let mut module = ModuleState::new(ModuleId::Network);
    module.icon = icon.map(Arc::new);
    module.level = status.level();
    module.active = status.connected;
    module.urgent = !status.connected;
    module.label = status.summary();
    module.tooltip = status.summary();
    module.title = status.title().to_string();
    module.detail = status.detail();
    module
}
