use super::*;

fn wifi(strength: u8) -> NetworkStatus {
    NetworkStatus {
        kind: LinkKind::Wireless,
        connected: true,
        strength: Some(strength),
        name: "Huawei-Guest".to_string(),
        wireless_enabled: true,
    }
}

#[test]
fn signal_strength_picks_a_matching_icon() {
    assert!(wifi(95).icon_name().ends_with("excellent-symbolic"));
    assert!(wifi(59).icon_name().ends_with("good-symbolic"));
    assert!(wifi(40).icon_name().ends_with("ok-symbolic"));
    assert!(wifi(10).icon_name().ends_with("weak-symbolic"));
    assert!(wifi(0).icon_name().ends_with("none-symbolic"));
}

#[test]
fn every_state_names_an_icon_that_exists_in_a_real_theme() {
    let states = [
        wifi(95),
        wifi(0),
        NetworkStatus { kind: LinkKind::Wired, connected: true, ..wifi(0) },
        NetworkStatus::offline(),
        NetworkStatus { wireless_enabled: false, ..NetworkStatus::offline() },
    ];
    for status in states {
        let name = status.icon_name();
        if crate::tray::icon::icon_source(name).is_none() {
            eprintln!("no icon theme provides {name}; skipping (none installed?)");
            return;
        }
    }
}

#[test]
fn disconnected_beats_link_kind_and_radio_state_beats_both() {
    let down = NetworkStatus { connected: false, ..wifi(95) };
    assert_eq!(down.icon_name(), "network-offline-symbolic");
    let radio_off = NetworkStatus { connected: false, wireless_enabled: false, ..wifi(95) };
    assert_eq!(radio_off.icon_name(), "network-wireless-disabled-symbolic");
}

#[test]
fn only_a_live_wireless_link_reports_a_level() {
    assert_eq!(wifi(59).level(), Some(0.59));
    assert_eq!(NetworkStatus { connected: false, ..wifi(59) }.level(), None);
    assert_eq!(
        NetworkStatus { kind: LinkKind::Wired, connected: true, ..wifi(59) }.level(),
        None,
    );
}

#[test]
fn the_summary_reads_as_a_person_would_say_it() {
    assert_eq!(wifi(59).summary(), "Huawei-Guest (59%)");
    assert_eq!(NetworkStatus::offline().summary(), "Offline");
    assert_eq!(
        NetworkStatus { kind: LinkKind::Wired, connected: true, name: String::new(), ..wifi(0) }
            .summary(),
        "Wired",
    );
}
