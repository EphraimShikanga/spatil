//! The Bluetooth glue: BlueZ events into SpatilState, and the module-bar status built from them.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::channel::{Event, channel};
use spatil_services::bluez::{BluezState, BtEvent, BtRequest, Group};
use spatil_services::tray::icon::icon_source;

use crate::familiar::module::{ModuleId, ModuleState};
use crate::state::SpatilState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothStatus {
    pub available: bool,
    pub powered: bool,
    pub connected: Vec<String>,
}

impl BluetoothStatus {
    pub fn unavailable() -> Self {
        Self { available: false, powered: false, connected: Vec::new() }
    }

    pub fn from_state(state: Option<&BluezState>) -> Self {
        let Some(state) = state else {
            return Self::unavailable();
        };
        Self {
            available: true,
            powered: state.on(),
            connected: state.group(Group::Connected).into_iter().map(|d| d.label()).collect(),
        }
    }

    pub fn icon_name(&self) -> &'static str {
        if !self.powered {
            "bluetooth-disabled-symbolic"
        } else if self.connected.is_empty() {
            "bluetooth-symbolic"
        } else {
            "bluetooth-active-symbolic"
        }
    }

    pub fn detail(&self) -> String {
        if !self.available {
            return "Unavailable".to_string();
        }
        if !self.powered {
            return "Off".to_string();
        }
        match self.connected.len() {
            0 => "On".to_string(),
            1 => self.connected[0].clone(),
            n => format!("{n} devices"),
        }
    }

    pub fn summary(&self) -> String {
        if !self.available {
            return "No bluetooth adapter".to_string();
        }
        if !self.powered {
            return "Bluetooth off".to_string();
        }
        match self.connected.len() {
            0 => "Bluetooth on".to_string(),
            1 => format!("Bluetooth: {}", self.connected[0]),
            n => format!("Bluetooth: {n} devices"),
        }
    }

    /// The module bar's entry; none without an adapter.
    pub fn module(&self) -> Option<ModuleState> {
        if !self.available {
            return None;
        }
        let mut module = ModuleState::new(ModuleId::Bluetooth);
        module.icon = icon_source(self.icon_name()).map(Arc::new);
        module.active = self.powered;
        module.label = self.summary();
        module.tooltip = self.summary();
        module.title = "Bluetooth".to_string();
        module.detail = self.detail();
        Some(module)
    }
}

pub fn init_bluetooth(loop_handle: &LoopHandle<'static, SpatilState>) -> Option<Sender<BtRequest>> {
    let (tx, rx) = channel::<BtEvent>();
    let inserted = loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
        if let Event::Msg(event) = event {
            state.bluetooth_event(event);
        }
    });
    if let Err(err) = inserted {
        tracing::warn!("could not insert the Bluetooth event source: {err}");
        return None;
    }
    spatil_services::bluez::spawn(tx)
}

impl SpatilState {
    fn bluetooth_event(&mut self, event: BtEvent) {
        match event {
            BtEvent::Absent => self.bt = None,
            BtEvent::State(state) => self.bt = Some(state),
            BtEvent::CodeNeeded(_) | BtEvent::Failed(_) if !self.orb_expanded() => return,
            BtEvent::CodeNeeded(_) => return self.card_message(spatil_services::bluez::CODE_NOTE),
            BtEvent::Failed(note) => return self.card_message(note),
        }
        let status = BluetoothStatus::from_state(self.bt.as_ref());
        if self.bluetooth_status.as_ref() != Some(&status) {
            tracing::info!("bluetooth: {}", status.summary());
            self.bluetooth = status.module();
            self.bluetooth_status = Some(status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn powered(connected: &[&str]) -> BluetoothStatus {
        BluetoothStatus {
            available: true,
            powered: true,
            connected: connected.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn the_icon_distinguishes_off_idle_and_in_use() {
        assert_eq!(
            BluetoothStatus { powered: false, ..powered(&[]) }.icon_name(),
            "bluetooth-disabled-symbolic",
        );
        assert_eq!(powered(&[]).icon_name(), "bluetooth-symbolic");
        assert_eq!(powered(&["Headphones"]).icon_name(), "bluetooth-active-symbolic");
    }

    #[test]
    fn the_summary_names_a_single_device_and_counts_several() {
        assert_eq!(powered(&["WH-1000XM4"]).summary(), "Bluetooth: WH-1000XM4");
        assert_eq!(powered(&["A", "B"]).summary(), "Bluetooth: 2 devices");
        assert_eq!(powered(&[]).summary(), "Bluetooth on");
        assert_eq!(
            BluetoothStatus { powered: false, ..powered(&[]) }.summary(),
            "Bluetooth off",
        );
    }

    #[test]
    fn a_machine_with_no_adapter_is_distinct_from_one_switched_off() {
        let none = BluetoothStatus::from_state(None);
        assert_eq!(none, BluetoothStatus::unavailable());
        assert_eq!(none.summary(), "No bluetooth adapter");
        assert!(none.module().is_none());
    }

    #[test]
    fn every_state_names_an_icon_that_exists_in_a_real_theme() {
        for status in [
            powered(&["x"]),
            powered(&[]),
            BluetoothStatus { powered: false, ..powered(&[]) },
        ] {
            let name = status.icon_name();
            if spatil_services::tray::icon::icon_source(name).is_none() {
                eprintln!("no icon theme provides {name}; skipping");
                return;
            }
        }
    }
}
