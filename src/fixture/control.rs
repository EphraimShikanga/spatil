use crate::familiar::control::{Battery, ControlData, TrayEntry, WifiNetwork};

/// The overview's sample data (stage 2's fixture).
pub fn sample() -> ControlData {
    let net = |ssid: &str, strength: u8, secured: bool, freq: u32| WifiNetwork {
        ssid: ssid.to_string(),
        strength,
        secured,
        enterprise: false,
        frequency_mhz: freq,
        saved: false,
    };
    ControlData {
        wifi_available: true,
        wifi_on: true,
        wifi_blocked: false,
        wifi_connecting: false,
        current: Some(WifiNetwork { saved: true, ..net("AUDREY", 55, true, 5180) }),
        networks: vec![
            net("Kamau_Home", 82, true, 2437),
            net("HomeNet-5G", 61, true, 5240),
            net("Office-Guest", 41, false, 2412),
            net("Mifi-2A7C", 18, true, 2462),
        ],
        bluetooth_on: true,
        bluetooth_blocked: false,
        bluetooth_device: Some("Headphones".to_string()),
        battery: Some(Battery { percent: 72, seconds: Some(4 * 3600 + 10 * 60) }),
        volume: 0.74,
        output: "Speakers".to_string(),
        brightness: Some(0.60),
        display: "Built-in".to_string(),
        tray: ["dest:fixture:cloud", "dest:fixture:chat", "dest:fixture:shield"]
            .into_iter()
            .map(|key| TrayEntry { key: key.to_string(), module: None })
            .collect(),
        date: "Friday 27 November".to_string(),
    }
}
