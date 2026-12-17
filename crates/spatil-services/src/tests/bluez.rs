use super::*;

fn v<'a>(value: impl Into<Value<'a>>) -> OwnedValue {
    value.into().try_to_owned().unwrap()
}

fn props(pairs: Vec<(&str, OwnedValue)>) -> Props {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn device_props(address: &str, name: Option<&str>, icon: Option<&str>, paired: bool, connected: bool) -> Props {
    let mut p = props(vec![("Address", v(address)), ("Paired", v(paired)), ("Connected", v(connected)), ("Trusted", v(paired))]);
    if let Some(name) = name {
        p.insert("Name".into(), v(name));
        p.insert("Alias".into(), v(name));
    } else {
        p.insert("Alias".into(), v(address.replace(':', "-")));
    }
    if let Some(icon) = icon {
        p.insert("Icon".into(), v(icon));
    }
    p
}

fn adapter_props(powered: bool, discovering: bool) -> Interfaces {
    HashMap::from([(
        ADAPTER.to_string(),
        props(vec![("Powered", v(powered)), ("Discovering", v(discovering)), ("PowerState", v(if powered { "on" } else { "off" }))]),
    )])
}

/// The design's four devices, plus an unnamed beacon and one on another adapter.
fn fixture() -> Model {
    let dev = |p: Props| HashMap::from([(DEVICE.to_string(), p)]);
    let mut headphones = dev(device_props("AA:00:00:00:00:01", Some("Headphones"), Some("audio-headset"), true, true));
    headphones.insert(BATTERY.to_string(), props(vec![("Percentage", v(80u8))]));
    let mut keyboard = dev(device_props("AA:00:00:00:00:02", Some("Keyboard"), Some("input-keyboard"), true, true));
    keyboard.insert(BATTERY.to_string(), props(vec![("Percentage", v(45u8))]));
    let objects: HashMap<String, Interfaces> = HashMap::from([
        ("/org/bluez".to_string(), HashMap::from([("org.bluez.AgentManager1".to_string(), Props::new())])),
        ("/org/bluez/hci0".to_string(), adapter_props(true, true)),
        ("/org/bluez/hci0/dev_AA_00_00_00_00_01".to_string(), headphones),
        ("/org/bluez/hci0/dev_AA_00_00_00_00_02".to_string(), keyboard),
        ("/org/bluez/hci0/dev_AA_00_00_00_00_03".to_string(), dev(device_props("AA:00:00:00:00:03", Some("Kitchen speaker"), Some("audio-card"), true, false))),
        ("/org/bluez/hci0/dev_AA_00_00_00_00_04".to_string(), dev(device_props("AA:00:00:00:00:04", Some("Phone"), Some("phone"), false, false))),
        ("/org/bluez/hci0/dev_AA_00_00_00_00_05".to_string(), dev(device_props("AA:00:00:00:00:05", None, None, false, false))),
        ("/org/bluez/hci1".to_string(), adapter_props(false, false)),
        ("/org/bluez/hci1/dev_BB_00_00_00_00_01".to_string(), dev(device_props("BB:00:00:00:00:01", Some("Elsewhere"), None, true, true))),
    ]);
    Model::from_managed(&objects)
}

fn state(model: &Model) -> BluezState {
    model.snapshot(Rfkill { present: true, ..Rfkill::default() }, &BTreeMap::new()).unwrap()
}

fn names(devices: Vec<&Device>) -> Vec<String> {
    devices.into_iter().map(Device::label).collect()
}

const HEADPHONES: &str = "/org/bluez/hci0/dev_AA_00_00_00_00_01";

#[test]
fn devices_fall_into_connected_paired_and_nearby() {
    let s = state(&fixture());
    assert_eq!(names(s.group(Group::Connected)), ["Headphones", "Keyboard"]);
    assert_eq!(names(s.group(Group::Paired)), ["Kitchen speaker"]);
    assert_eq!(names(s.group(Group::Nearby)), ["Phone"], "unnamed devices and other adapters stay out");
    assert_eq!(s.devices.len(), 4);
    assert!(s.searching());
}

#[test]
fn battery_and_playing_sound_make_the_connected_detail() {
    let s = state(&fixture());
    let playing = HashSet::from(["aa:00:00:00:00:01".to_string()]);
    let detail = |label: &str| s.devices.iter().find(|d| d.label() == label).unwrap().detail(&playing);
    assert_eq!(detail("Headphones"), "Battery 80% · playing sound");
    assert_eq!(detail("Keyboard"), "Battery 45%");
    assert_eq!(detail("Kitchen speaker"), "Not connected");
    assert_eq!(detail("Phone"), "Not paired");
    let bare = Device { connected: true, paired: true, address: "X".into(), ..Device::default() };
    assert_eq!(bare.detail(&HashSet::new()), "Connected");
    assert_eq!(bare.detail(&HashSet::from(["x".to_string()])), "Connected · playing sound");
}

#[test]
fn battery_follows_its_own_interface() {
    let mut model = fixture();
    model.properties_changed(HEADPHONES, BATTERY, &props(vec![("Percentage", v(79u8))]), &[]);
    assert_eq!(state(&model).devices[0].battery, Some(79));
    model.interfaces_removed(HEADPHONES, &[BATTERY.to_string()]);
    assert_eq!(state(&model).devices[0].battery, None);
    assert_eq!(state(&model).devices[0].detail(&HashSet::new()), "Connected");
}

#[test]
fn icons_map_onto_the_design_set() {
    assert_eq!(DeviceIcon::from_bluez(Some("audio-headphones")), DeviceIcon::Headphones);
    assert_eq!(DeviceIcon::from_bluez(Some("audio-headset")), DeviceIcon::Headphones);
    assert_eq!(DeviceIcon::from_bluez(Some("input-keyboard")), DeviceIcon::Keyboard);
    assert_eq!(DeviceIcon::from_bluez(Some("audio-card")), DeviceIcon::Speaker);
    assert_eq!(DeviceIcon::from_bluez(Some("audio-speakers")), DeviceIcon::Speaker);
    assert_eq!(DeviceIcon::from_bluez(Some("phone")), DeviceIcon::Phone);
    assert_eq!(DeviceIcon::from_bluez(Some("input-mouse")), DeviceIcon::Generic);
    assert_eq!(DeviceIcon::from_bluez(None), DeviceIcon::Generic);
    let s = state(&fixture());
    let icons: Vec<&str> = s.devices.iter().map(|d| d.icon().name()).collect();
    assert_eq!(icons, ["bt-headphones", "bt-keyboard", "bt-speaker", "bt-phone"]);
}

#[test]
fn signals_move_devices_between_groups() {
    let mut model = fixture();
    model.properties_changed(HEADPHONES, DEVICE, &props(vec![("Connected", v(false))]), &[]);
    let s = state(&model);
    assert_eq!(names(s.group(Group::Paired)), ["Headphones", "Kitchen speaker"]);
    let phone = "/org/bluez/hci0/dev_AA_00_00_00_00_04";
    model.properties_changed(phone, DEVICE, &props(vec![("Paired", v(true))]), &[]);
    assert!(state(&model).group(Group::Nearby).is_empty());
    model.interfaces_removed(phone, &[DEVICE.to_string()]);
    assert_eq!(state(&model).devices.len(), 3);
    let added = HashMap::from([(DEVICE.to_string(), device_props("AA:00:00:00:00:09", Some("Watch"), None, false, false))]);
    model.interfaces_added("/org/bluez/hci0/dev_AA_00_00_00_00_09", &added);
    assert_eq!(names(state(&model).group(Group::Nearby)), ["Watch"]);
}

#[test]
fn pending_operations_relabel_and_lock_the_button() {
    let model = fixture();
    let speaker = "/org/bluez/hci0/dev_AA_00_00_00_00_03";
    let phone = "/org/bluez/hci0/dev_AA_00_00_00_00_04";
    let pending = BTreeMap::from([
        (speaker.to_string(), Pending::Connecting),
        (phone.to_string(), Pending::Pairing),
        ("/org/bluez/hci0/dev_gone".to_string(), Pending::Pairing),
    ]);
    let s = model.snapshot(Rfkill::default(), &pending).unwrap();
    assert_eq!(s.pending.len(), 2, "pending for vanished devices is dropped");
    let action = |label: &str| s.action(s.devices.iter().find(|d| d.label() == label).unwrap());
    assert_eq!(action("Kitchen speaker"), ("Connecting…", false));
    assert_eq!(action("Phone"), ("Pairing…", false));
    assert_eq!(action("Headphones"), ("Disconnect", true));
}

#[test]
fn the_overview_detail_names_the_first_connected_device() {
    let mut model = fixture();
    assert_eq!(overview_detail(Some(&state(&model))), "Headphones");
    for path in [HEADPHONES, "/org/bluez/hci0/dev_AA_00_00_00_00_02"] {
        model.properties_changed(path, DEVICE, &props(vec![("Connected", v(false))]), &[]);
    }
    assert_eq!(overview_detail(Some(&state(&model))), "On");
    model.properties_changed("/org/bluez/hci0", ADAPTER, &props(vec![("Powered", v(false))]), &[]);
    assert_eq!(overview_detail(Some(&state(&model))), "Off");
    assert_eq!(overview_detail(None), "Unavailable");
}

#[test]
fn no_adapter_is_absent() {
    let mut model = fixture();
    model.interfaces_removed("/org/bluez/hci0", &[ADAPTER.to_string()]);
    model.interfaces_removed("/org/bluez/hci1", &[ADAPTER.to_string()]);
    assert_eq!(model.snapshot(Rfkill::default(), &BTreeMap::new()), None);
    assert_eq!(Model::default().snapshot(Rfkill::default(), &BTreeMap::new()), None);
}

#[test]
fn rfkill_blocks_drive_the_switch() {
    let s = state(&fixture());
    assert_eq!(s.switch(), Switch::On);
    let soft = BluezState { rfkill: Rfkill { present: true, soft: true, hard: false }, ..s.clone() };
    assert_eq!((soft.switch(), soft.overview_detail().as_str()), (Switch::Off, "Off"));
    let hard = BluezState { rfkill: Rfkill { present: true, soft: false, hard: true }, ..s };
    assert_eq!((hard.switch(), hard.overview_detail().as_str()), (Switch::Disabled, "Off"));
}

#[test]
fn power_requests_unblock_first_and_refuse_a_hard_block() {
    let none = Rfkill::default();
    let soft = Rfkill { present: true, soft: true, hard: false };
    let hard = Rfkill { present: true, soft: true, hard: true };
    assert_eq!(power_plan(true, none), PowerPlan::Set);
    assert_eq!(power_plan(true, soft), PowerPlan::Unblock);
    assert_eq!(power_plan(true, hard), PowerPlan::Refuse);
    assert_eq!(power_plan(false, soft), PowerPlan::Set);
    let blocked = Adapter { power_state: Some("off-blocked".into()), ..Adapter::default() };
    let off = Adapter { power_state: Some("off".into()), ..Adapter::default() };
    assert!(!ready_after_unblock(Some(&blocked), none), "wait for BlueZ to see the unblock");
    assert!(ready_after_unblock(Some(&off), none));
    assert!(!ready_after_unblock(Some(&off), soft));
    assert!(!ready_after_unblock(None, none));
    assert_eq!(rfkill_unblock_event(), [0, 0, 0, 0, RFKILL_TYPE_BLUETOOTH, RFKILL_OP_CHANGE_ALL, 0, 0]);
}

#[test]
fn rfkill_parses_bluetooth_entries_only() {
    let root = std::env::temp_dir().join(format!("spatil-rfkill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let entry = |name: &str, kind: &str, soft: &str, hard: &str| {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, value) in [("type", kind), ("soft", soft), ("hard", hard)] {
            std::fs::write(dir.join(file), format!("{value}\n")).unwrap();
        }
    };
    assert_eq!(read_rfkill(&root), Rfkill::default(), "a missing tree is no switch");
    entry("rfkill0", "bluetooth", "0", "0");
    entry("rfkill1", "wlan", "1", "1");
    assert_eq!(read_rfkill(&root), Rfkill { present: true, soft: false, hard: false });
    entry("rfkill2", "bluetooth", "1", "0");
    assert_eq!(read_rfkill(&root), Rfkill { present: true, soft: true, hard: false });
    entry("rfkill0", "bluetooth", "0", "1");
    assert_eq!(read_rfkill(&root), Rfkill { present: true, soft: true, hard: true });
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn adapter_signals_update_power_and_discovery() {
    let mut model = fixture();
    let changed = props(vec![("Discovering", v(false)), ("PowerState", v("off-blocked")), ("Powered", v(false))]);
    model.properties_changed("/org/bluez/hci0", ADAPTER, &changed, &[]);
    let a = model.adapter().unwrap();
    assert_eq!((a.powered, a.discovering, a.power_state.as_deref()), (false, false, Some("off-blocked")));
    assert_eq!(a.path, "/org/bluez/hci0", "the first adapter by path is the one shown");
}

#[test]
fn nearby_keeps_the_five_strongest() {
    let mut model = fixture();
    let rssi = [Some(-40i16), Some(-90), None, Some(-60), Some(-70), Some(-50), Some(-80)];
    for (n, r) in rssi.iter().enumerate() {
        let path = format!("/org/bluez/hci0/dev_CC_{n}");
        let mut p = device_props(&format!("CC:00:00:00:00:0{n}"), Some(&format!("Near {n}")), None, false, false);
        if let Some(r) = r {
            p.insert("RSSI".into(), v(*r));
        }
        model.interfaces_added(&path, &HashMap::from([(DEVICE.to_string(), p)]));
    }
    // The fixture's Phone has no RSSI either, so it and "Near 2" fall to the end.
    let s = state(&model);
    assert_eq!(names(s.group(Group::Nearby)), ["Near 0", "Near 3", "Near 4", "Near 5", "Near 6"]);
    assert!(s.devices.iter().all(|d| d.rssi.is_none()));
    assert_eq!(names(s.group(Group::Connected)).len(), 2, "the cap is Nearby's only");
    model.properties_changed("/org/bluez/hci0/dev_CC_2", DEVICE, &props(vec![("RSSI", v(-30i16))]), &[]);
    assert_eq!(names(state(&model).group(Group::Nearby)), ["Near 0", "Near 2", "Near 3", "Near 4", "Near 5"]);
    let before = state(&model);
    model.properties_changed("/org/bluez/hci0/dev_CC_0", DEVICE, &props(vec![("RSSI", v(-41i16))]), &[]);
    assert_eq!(state(&model), before, "RSSI jitter inside the top five publishes nothing");
    model.properties_changed("/org/bluez/hci0/dev_CC_2", DEVICE, &Props::new(), &["RSSI".to_string()]);
    assert!(!names(state(&model).group(Group::Nearby)).contains(&"Near 2".to_string()));
}

#[test]
fn failures_read_as_placeholder_notes() {
    assert_eq!(failure_note("Connect", "Headphones").as_deref(), Some("Couldn't connect to Headphones"));
    assert_eq!(failure_note("Pair", "Phone").as_deref(), Some("Couldn't pair with Phone"));
    assert_eq!(failure_note("Disconnect", "Phone"), None);
    assert!(benign("Pair", "org.bluez.Error.AlreadyExists"));
    assert!(benign("Connect", "org.bluez.Error.AlreadyConnected"));
    assert!(!benign("Connect", "org.bluez.Error.InProgress"), "stays pending instead");
    assert!(!benign("Connect", "org.bluez.Error.Failed"));
    assert!(!benign("Pair", "org.bluez.Error.AuthenticationFailed"));
}

#[test]
fn alias_wins_over_name_and_unnamed_devices_use_their_address() {
    let mut p = device_props("AA:00:00:00:00:07", Some("WH-1000XM4"), None, true, false);
    p.insert("Alias".into(), v("My headphones"));
    assert_eq!(Device::from_props("/d", &p).label(), "My headphones");
    let paired_unnamed = Device::from_props("/d", &device_props("AA:00:00:00:00:08", None, None, true, false));
    assert_eq!((paired_unnamed.group(), paired_unnamed.label().as_str()), (Some(Group::Paired), "AA-00-00-00-00-08"));
}
