use super::*;

fn profiles_value(names: &[&str]) -> OwnedValue {
    let entries: Vec<HashMap<String, Value<'_>>> = names
        .iter()
        .map(|n| HashMap::from([("Profile".to_string(), Value::from(*n)), ("Driver".to_string(), Value::from("tuned"))]))
        .collect();
    Value::from(entries).try_into().unwrap()
}

fn ppd(active: &str, names: &[&str]) -> HashMap<String, OwnedValue> {
    HashMap::from([
        ("ActiveProfile".to_string(), OwnedValue::from(zbus::zvariant::Str::from(active.to_string()))),
        ("Profiles".to_string(), profiles_value(names)),
    ])
}

#[test]
fn profile_names_round_trip() {
    for p in Profile::ALL {
        assert_eq!(Profile::from_name(p.name()), Some(p));
    }
    assert_eq!(Profile::from_name("quiet"), None);
    assert_eq!(Profile::Balanced.index(), 1);
}

#[test]
fn the_profiles_list_yields_each_profile_key() {
    let value = profiles_value(&["power-saver", "balanced", "performance"]);
    assert_eq!(profile_names(&value), vec!["power-saver", "balanced", "performance"]);
    assert!(profile_names(&Value::from(3u32)).is_empty());
    let no_key: Vec<HashMap<String, Value<'_>>> = vec![HashMap::from([("Driver".to_string(), Value::from("x"))])];
    assert!(profile_names(&Value::from(no_key)).is_empty());
}

#[test]
fn a_missing_profile_is_unavailable() {
    assert_eq!(availability(&["power-saver".into(), "balanced".into()]), [true, true, false]);
    assert_eq!(availability(&[]), [false, false, false]);
    let p = Profiles::from_properties(&ppd("balanced", &["power-saver", "balanced"]));
    assert_eq!(p, Profiles::Present { active: Some(Profile::Balanced), available: [true, true, false] });
    assert!(p.can_set(Profile::PowerSaver));
    assert!(!p.can_set(Profile::Performance));
    assert!(!Profiles::Absent.can_set(Profile::Balanced));
}

#[test]
fn the_active_profile_is_read() {
    let p = Profiles::from_properties(&ppd("performance", &["power-saver", "balanced", "performance"]));
    assert_eq!(p, Profiles::Present { active: Some(Profile::Performance), available: [true; 3] });
    let odd = Profiles::from_properties(&ppd("quiet", &["balanced"]));
    assert_eq!(odd, Profiles::Present { active: None, available: [false, true, false] }, "a custom profile highlights no segment");
}

#[test]
fn upower_states_map_to_charge() {
    assert_eq!(Charge::from_upower(1), Charge::Charging);
    assert_eq!(Charge::from_upower(2), Charge::Discharging);
    assert_eq!(Charge::from_upower(3), Charge::Discharging);
    assert_eq!(Charge::from_upower(4), Charge::Full);
    assert_eq!(Charge::from_upower(5), Charge::Pending);
    assert_eq!(Charge::from_upower(6), Charge::Pending);
    assert_eq!(Charge::from_upower(0), Charge::Unknown);
}

#[test]
fn durations_pad_minutes_after_hours() {
    assert_eq!(duration(4 * 3600 + 10 * 60).as_deref(), Some("4 h 10 min"));
    assert_eq!(duration(3600 + 5 * 60).as_deref(), Some("1 h 05 min"));
    assert_eq!(duration(2 * 3600).as_deref(), Some("2 h 00 min"));
    assert_eq!(duration(45 * 60).as_deref(), Some("45 min"));
    assert_eq!(duration(89).as_deref(), Some("1 min"), "rounded to the nearest minute");
    assert_eq!(duration(10).as_deref(), Some("1 min"), "never 0 min");
    assert_eq!(duration(3599 + 30).as_deref(), Some("1 h 00 min"));
    assert_eq!(duration(0), None);
    assert_eq!(duration(-1), None);
}

#[test]
fn the_headline_follows_the_design() {
    assert_eq!(headline(Charge::Discharging, 15_000), "4 h 10 min left");
    assert_eq!(headline(Charge::Charging, 3_900), "1 h 05 min until full");
    assert_eq!(headline(Charge::Full, 0), "Fully charged");
    assert_eq!(headline(Charge::Full, 3_900), "Fully charged");
    assert_eq!(headline(Charge::Discharging, 0), "Calculating…", "UPower still estimating");
    assert_eq!(headline(Charge::Charging, -1), "Calculating…");
    assert_eq!(headline(Charge::Unknown, 100), "Calculating…");
    assert_eq!(headline(Charge::Pending, 100), "Not charging", "held by a charge threshold");
}

#[test]
fn the_detail_names_the_supply_and_health() {
    assert_eq!(detail(Charge::Discharging, Some(94.2)), "On battery · health 94%");
    assert_eq!(detail(Charge::Charging, Some(93.6)), "Charging · health 94%");
    assert_eq!(detail(Charge::Full, Some(78.671)), "Plugged in · health 79%");
    assert_eq!(detail(Charge::Pending, Some(94.0)), "Plugged in · health 94%");
    assert_eq!(detail(Charge::Pending, None), "Plugged in");
    assert_eq!(detail(Charge::Discharging, None), "On battery");
}

fn device(kind: u32, power_supply: bool, capacity: f64, design: f64) -> BatteryDevice {
    BatteryDevice { kind, power_supply, capacity, energy_full_design: design }
}

#[test]
fn health_is_the_system_batterys_capacity() {
    let bat0 = device(2, true, 78.671, 53.0145);
    assert_eq!(health(std::slice::from_ref(&bat0)), Some(78.671));
    let mouse = device(5, false, 50.0, 1.0);
    let line = device(1, true, 0.0, 0.0);
    assert_eq!(health(&[mouse, line, bat0]), Some(78.671), "peripherals and line power are ignored");
    assert_eq!(health(&[device(2, false, 90.0, 10.0)]), None, "a peripheral-reported battery is not the system's");
    assert_eq!(health(&[device(2, true, 0.0, 50.0)]), None, "Capacity 0 is unreported");
    assert_eq!(health(&[]), None);
}

#[test]
fn two_batteries_weigh_by_design_energy() {
    let h = health(&[device(2, true, 100.0, 30.0), device(2, true, 50.0, 10.0)]).unwrap();
    assert!((h - 87.5).abs() < 1e-9);
    let h = health(&[device(2, true, 80.0, 0.0), device(2, true, 90.0, 0.0)]).unwrap();
    assert!((h - 85.0).abs() < 1e-9);
    assert_eq!(health(&[device(2, true, 100.4, 50.0)]), Some(100.0), "clamped");
}

#[test]
fn battery_devices_parse_from_upower_properties() {
    let props = HashMap::from([
        ("Type".to_string(), OwnedValue::from(2u32)),
        ("PowerSupply".to_string(), OwnedValue::from(true)),
        ("Capacity".to_string(), OwnedValue::from(78.671f64)),
        ("EnergyFullDesign".to_string(), OwnedValue::from(53.0145f64)),
    ]);
    assert_eq!(BatteryDevice::from_properties(&props), device(2, true, 78.671, 53.0145));
    assert!(BatteryDevice::from_properties(&props).is_system_battery());
    assert_eq!(BatteryDevice::from_properties(&HashMap::new()), device(0, false, 0.0, 0.0));
}

#[test]
fn what_an_empty_battery_does_is_what_the_system_can_do() {
    assert_eq!(WhenEmpty::from_action("PowerOff"), Some(WhenEmpty::TurnsOff));
    assert_eq!(WhenEmpty::from_action("Hibernate"), Some(WhenEmpty::Sleeps));
    assert_eq!(WhenEmpty::from_action("Ignore"), None);
}
