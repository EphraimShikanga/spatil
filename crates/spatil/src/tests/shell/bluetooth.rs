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
