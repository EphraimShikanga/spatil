use super::*;

fn ap(ssid: &str, strength: u8) -> WifiNetwork {
    WifiNetwork { ssid: ssid.into(), strength, secured: true, enterprise: false, frequency_mhz: 2412, saved: false }
}

#[test]
fn signal_buckets_follow_the_defined_thresholds() {
    assert_eq!(signal_icon(70), "signal-strong");
    assert_eq!(signal_icon(69), "signal-good");
    assert_eq!(signal_icon(50), "signal-good");
    assert_eq!(signal_icon(30), "signal-fair");
    assert_eq!(signal_icon(29), "signal-weak");
}

#[test]
fn bands_are_named_by_frequency() {
    assert_eq!(band_name(2437), "2.4 GHz");
    assert_eq!(band_name(4899), "2.4 GHz");
    assert_eq!(band_name(5180), "5 GHz");
    assert_eq!(band_name(5924), "5 GHz");
    assert_eq!(band_name(5955), "6 GHz");
}

#[test]
fn access_points_are_deduplicated_filtered_and_sorted() {
    let aps = [ap("Home", 40), ap("", 90), ap("Home", 75), ap("Harbour", 99), ap("Cafe", 60), ap("Attic", 60)];
    let rows = visible_networks(&aps, Some("Harbour"));
    let names: Vec<(&str, u8)> = rows.iter().map(|r| (r.ssid.as_str(), r.strength)).collect();
    assert_eq!(names, vec![("Home", 75), ("Attic", 60), ("Cafe", 60)]);
}
