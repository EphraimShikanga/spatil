use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::nm::{self, NetEvent, NetRequest};

use crate::state::SpatilState;

pub fn init_nm(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<std::sync::mpsc::Sender<NetRequest>> {
    let (tx, rx) = channel::<NetEvent>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        state.wake("the network");
        if let Event::Msg(event) = event {
            match event {
                NetEvent::State(net) => state.net = net,
                NetEvent::WrongPassword(ssid) => state.shell.wifi_wrong_password(ssid),
                NetEvent::Failed(ssid) => state.shell.wifi_failed(ssid),
            }
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the Wi-Fi event source: {err}");
        return None;
    }
    nm::spawn(tx)
}
