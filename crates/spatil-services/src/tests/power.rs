use super::*;

fn battery(percentage: f64, charging: bool) -> BatteryStatus {
    BatteryStatus {
        present: true,
        percentage,
        charge: if charging { Charge::Charging } else { Charge::Discharging },
        charging,
        full: false,
        upower_icon: String::new(),
        seconds: 0,
    }
}

#[test]
fn upower_names_the_icon_when_it_offers_one() {
    let mut status = battery(63.0, false);
    status.upower_icon = "battery-level-60-symbolic".to_string();
    assert_eq!(status.icon_name(), "battery-level-60-symbolic");
}

#[test]
fn without_upowers_name_the_level_is_rounded_to_a_stock_icon() {
    assert_eq!(battery(63.0, false).icon_name(), "battery-level-60-symbolic");
    assert_eq!(battery(97.0, false).icon_name(), "battery-full-symbolic");
    assert_eq!(battery(63.0, true).icon_name(), "battery-level-60-charging-symbolic");
    assert_eq!(battery(0.0, false).icon_name(), "battery-level-0-symbolic");
}

#[test]
fn only_a_draining_battery_is_urgent() {
    assert!(battery(9.0, false).urgent());
    assert!(!battery(9.0, true).urgent(), "charging is not an emergency");
    assert!(!battery(80.0, false).urgent());
    assert!(!BatteryStatus::absent().urgent());
}

#[test]
fn a_desktop_without_a_battery_reports_no_level() {
    assert_eq!(BatteryStatus::absent().level(), None);
    assert_eq!(BatteryStatus::absent().summary(), "No battery");
    assert_eq!(battery(50.0, false).level(), Some(0.5));
}

#[test]
fn the_summary_distinguishes_charging_from_full() {
    assert_eq!(battery(63.0, false).summary(), "Battery 63%");
    assert_eq!(battery(63.0, true).summary(), "Battery 63% (charging)");
    let full = BatteryStatus { full: true, ..battery(100.0, true) };
    assert_eq!(full.summary(), "Battery 100% (full)");
}
