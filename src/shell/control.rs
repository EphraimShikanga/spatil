//! What the control centre shows: live from the services, or the design's sample data.

#[derive(Debug, Clone, PartialEq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub strength: u8,
    pub secured: bool,
    pub frequency_mhz: u32,
    /// A saved NetworkManager connection exists for it.
    pub saved: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Battery {
    pub percent: u8,
    /// Time to empty, or to full while charging.
    pub seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayEntry {
    /// Key of the uploaded icon in `WgpuState::tray_icons`.
    pub key: String,
    /// The tray item behind it, for click, right-click and scroll; none in the fixture.
    pub module: Option<crate::shell::module::ModuleId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ControlData {
    pub wifi_available: bool,
    pub wifi_on: bool,
    pub current: Option<WifiNetwork>,
    pub networks: Vec<WifiNetwork>,
    pub bluetooth_on: bool,
    pub bluetooth_device: Option<String>,
    pub battery: Option<Battery>,
    pub volume: f32,
    pub output: String,
    pub brightness: Option<f32>,
    pub tray: Vec<TrayEntry>,
    pub date: String,
}

/// `dev/familiar-design/PROMPT-stage2.md`'s fixture: the design's sample data.
pub fn design_fixture() -> ControlData {
    let net = |ssid: &str, strength: u8, secured: bool, freq: u32| WifiNetwork {
        ssid: ssid.to_string(),
        strength,
        secured,
        frequency_mhz: freq,
        saved: false,
    };
    ControlData {
        wifi_available: true,
        wifi_on: true,
        current: Some(WifiNetwork { saved: true, ..net("AUDREY", 55, true, 5180) }),
        networks: vec![
            net("Kamau_Home", 82, true, 2437),
            net("HomeNet-5G", 61, true, 5240),
            net("Office-Guest", 41, false, 2412),
            net("Mifi-2A7C", 18, true, 2462),
        ],
        bluetooth_on: true,
        bluetooth_device: Some("Headphones".to_string()),
        battery: Some(Battery { percent: 72, seconds: Some(4 * 3600 + 10 * 60) }),
        volume: 0.74,
        output: "Speakers".to_string(),
        brightness: Some(0.60),
        tray: ["dest:fixture:cloud", "dest:fixture:chat", "dest:fixture:shield"]
            .into_iter()
            .map(|key| TrayEntry { key: key.to_string(), module: None })
            .collect(),
        date: "Friday 27 November".to_string(),
    }
}
