use super::*;

fn brightness(c: [f32; 3]) -> f32 {
    c.iter().sum::<f32>() / 3.0
}

#[test]
fn noon_is_bright_with_the_sun_up_and_midnight_dark_with_stars() {
    let (noon, midnight) = (sky_at(12.0), sky_at(0.0));
    assert!(brightness(noon.zenith) > brightness(midnight.zenith) * 3.0);
    assert!(noon.sun[1] > 0.5 && noon.night == 0.0);
    assert!(midnight.night == 1.0, "the stars are out");
    assert!(midnight.sun[1] > 0.0, "the moon is up at night, not under the water");
}

#[test]
fn the_palette_hits_its_keys_and_wraps_around_midnight() {
    assert_eq!(sky_at(10.0).zenith, rgb(0x1f4a78));
    assert_eq!(sky_at(24.0), sky_at(0.0));
    assert_eq!(sky_at(-1.0), sky_at(23.0));
    let (a, b) = (sky_at(17.99), sky_at(18.01));
    assert!((brightness(a.horizon) - brightness(b.horizon)).abs() < 0.01, "no jump between keys");
}

#[test]
fn the_sun_and_then_the_moon_cross_the_view_and_set_under_the_horizon() {
    let at = |hour| sky_at(hour).on_arc(-0.1, 0.4, 0.12);
    let azimuth = |s: &Sky| s.sun[0].atan2(-s.sun[2]);
    for (rise, top, moon) in [(6.0, 12.0, false), (18.5, 23.9, true)] {
        let (first, high) = (at(rise), at(top));
        assert_eq!((first.moon, high.moon), (moon, moon));
        assert!(first.sun[1] < 0.02, "it starts at the water");
        assert!((high.sun[1].asin() - 0.12).abs() < 0.005, "it tops out in view");
        assert!(azimuth(&first) < azimuth(&high));
    }
    assert!((azimuth(&at(18.0)) - 0.4).abs() < 0.01, "it sets at the right");
}
