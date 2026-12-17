use super::*;

fn owned(v: Value<'_>) -> OwnedValue {
    OwnedValue::try_from(v).expect("owned value")
}

fn ap(ssid: &str, strength: u8, freq: u32, rsn: u32) -> Ap {
    Ap { ssid: ssid.into(), strength, frequency: freq, flags: (rsn != 0) as u32, wpa: 0, rsn }
}

fn model() -> Model {
    let mut m = Model {
        present: true,
        wireless_enabled: true,
        hardware_enabled: true,
        device: Some("/dev/3".into()),
        device_state: 30,
        ..Model::default()
    };
    m.aps.insert("/ap/1".into(), ap("Home", 40, 2437, 0x188));
    m.aps.insert("/ap/2".into(), ap("Home", 75, 5180, 0x188));
    m.aps.insert("/ap/3".into(), ap("Eduroam", 60, 5240, 0x388));
    m
}

#[test]
fn access_point_properties_parse_from_dbus_values() {
    let props = HashMap::from([
        ("Ssid".to_string(), owned(Value::from(b"Kamau_Home".to_vec()))),
        ("Strength".to_string(), owned(Value::from(82u8))),
        ("Frequency".to_string(), owned(Value::from(2437u32))),
        ("Flags".to_string(), owned(Value::from(1u32))),
        ("RsnFlags".to_string(), owned(Value::from(0x188u32))),
    ]);
    let ap = Ap::from_props(&props);
    assert_eq!((ap.ssid.as_str(), ap.strength, ap.frequency), ("Kamau_Home", 82, 2437));
    let net = ap.network(false);
    assert!(net.secured && !net.enterprise);
    assert_eq!(net.frequency_mhz, 2437);
}

#[test]
fn enterprise_is_the_8021x_key_management_bit() {
    assert_eq!(security(0, 0, 0), (false, false), "open");
    assert_eq!(security(1, 0, 0), (true, false), "WEP");
    assert_eq!(security(1, 0, 0x188), (true, false), "WPA2-PSK");
    assert_eq!(security(1, 0, 0x488), (true, false), "WPA3-SAE");
    assert_eq!(security(1, 0x388, 0), (true, true), "WPA-Enterprise");
    assert_eq!(security(1, 0, 0x388), (true, true), "WPA2-Enterprise");
    assert_eq!(security(1, 0, 0x2000), (true, true), "Suite B 192");
}

#[test]
fn strength_changes_arrive_as_properties_changed() {
    let mut m = model();
    m.device_state = DEVICE_ACTIVATED;
    m.active_ap = Some("/ap/2".into());
    let changed = HashMap::from([("Strength".to_string(), owned(Value::from(33u8)))]);
    assert!(!m.apply_properties("/ap/2", IFACE_AP, &changed));
    assert_eq!(m.state().current.map(|n| n.strength), Some(33));
    let devices = HashMap::from([("Devices".to_string(), owned(Value::from(Vec::<u32>::new())))]);
    assert!(m.apply_properties(ROOT, IFACE_MANAGER, &devices), "a device change rereads");
}

#[test]
fn a_hard_block_reads_off_and_blocked() {
    let mut m = model();
    let changed = HashMap::from([("WirelessHardwareEnabled".to_string(), owned(Value::from(false)))]);
    m.apply_properties(ROOT, IFACE_MANAGER, &changed);
    let s = m.state();
    assert!(s.wifi_available && !s.wifi_on && s.wifi_blocked);
    assert!(s.networks.is_empty() && s.current.is_none());
}

#[test]
fn no_device_or_no_networkmanager_is_absent() {
    assert!(!Model::default().state().wifi_available);
    let m = Model { device: None, ..model() };
    assert_eq!(m.state(), NetState::default());
}

#[test]
fn connecting_shows_the_target_at_once_and_activated_makes_it_current() {
    let mut m = model();
    m.begin("Home", true);
    let s = m.state();
    assert!(s.connecting);
    assert_eq!(s.current.as_ref().map(|n| (n.ssid.as_str(), n.strength)), Some(("Home", 75)), "the strongest BSS");
    assert_eq!(m.settle("/active/9", ACTIVE_ACTIVATED), None, "not ours until NM names it");
    m.attempt.as_mut().unwrap().active = Some("/active/9".into());
    assert_eq!(m.settle("/active/9", 1), None, "still activating");
    m.device_state = DEVICE_ACTIVATED;
    m.active_ap = Some("/ap/2".into());
    assert!(m.settle("/active/9", ACTIVE_ACTIVATED).is_some());
    let s = m.state();
    assert!(!s.connecting);
    assert_eq!(s.current.map(|n| n.ssid), Some("Home".into()));
}

#[test]
fn an_unknown_target_still_shows_while_connecting() {
    let mut m = model();
    m.begin("Hidden-Cafe", false);
    let s = m.state();
    assert_eq!(s.current.map(|n| (n.ssid, n.secured)), Some(("Hidden-Cafe".into(), false)));
}

#[test]
fn an_activation_started_elsewhere_reads_as_connecting() {
    let mut m = model();
    m.active_ap = Some("/ap/3".into());
    m.device_state = 70;
    let s = m.state();
    assert!(s.connecting);
    assert_eq!(s.current.map(|n| (n.ssid, n.enterprise)), Some(("Eduroam".into(), true)));
}

#[test]
fn outcomes_tell_a_wrong_password_from_other_failures() {
    assert_eq!(outcome(1, 0, 0, true), None);
    assert_eq!(outcome(ACTIVE_ACTIVATED, 0, 0, true), Some(Outcome::Activated));
    assert_eq!(outcome(ACTIVE_DEACTIVATED, 9, 0, true), Some(Outcome::WrongPassword));
    assert_eq!(outcome(ACTIVE_DEACTIVATED, 0, 7, true), Some(Outcome::WrongPassword));
    assert_eq!(outcome(ACTIVE_DEACTIVATED, 9, 7, false), Some(Outcome::Failed), "a saved connection has no typed password");
    assert_eq!(outcome(ACTIVE_DEACTIVATED, 6, 0, true), Some(Outcome::Failed), "timeout");
    assert_eq!(outcome(ACTIVE_DEACTIVATED, REASON_USER, 0, true), Some(Outcome::Cancelled));
}
