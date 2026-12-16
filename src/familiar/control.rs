//! What the control centre shows: live from the services, or the design's sample data.

#[derive(Debug, Clone, PartialEq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub strength: u8,
    pub secured: bool,
    /// 802.1X: joined through the control app, not a password row.
    pub enterprise: bool,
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
    pub module: Option<crate::familiar::module::ModuleId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ControlData {
    pub wifi_available: bool,
    pub wifi_on: bool,
    pub wifi_blocked: bool,
    /// `current` is the network being joined, not yet connected.
    pub wifi_connecting: bool,
    pub current: Option<WifiNetwork>,
    pub networks: Vec<WifiNetwork>,
    pub bluetooth_on: bool,
    /// rfkill hard block: the chip and the switch are inert.
    pub bluetooth_blocked: bool,
    pub bluetooth_device: Option<String>,
    pub battery: Option<Battery>,
    pub volume: f32,
    pub output: String,
    pub brightness: Option<f32>,
    /// The brightness row's link: "Built-in" for the laptop's own panel.
    pub display: String,
    pub tray: Vec<TrayEntry>,
    pub date: String,
}
