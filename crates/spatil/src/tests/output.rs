use super::*;

fn pnp(id: &str) -> [u8; 2] {
    let c: Vec<u16> = id.bytes().map(|b| (b - b'A' + 1) as u16).collect();
    ((c[0] << 10) | (c[1] << 5) | c[2]).to_be_bytes()
}

fn text_descriptor(tag: u8, text: &str) -> [u8; 18] {
    let mut d = [0u8; 18];
    d[3] = tag;
    let mut body = [0x20u8; 13];
    let bytes = text.as_bytes();
    body[..bytes.len()].copy_from_slice(bytes);
    if bytes.len() < 13 {
        body[bytes.len()] = 0x0A;
    }
    d[5..].copy_from_slice(&body);
    d
}

/// A 1.4 base block: a 1920x1080@60 detailed timing, a name and a serial descriptor.
fn edid(make: &str, name: &str, serial: &str) -> Vec<u8> {
    let mut e = vec![0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
    e.extend_from_slice(&pnp(make));
    e.extend_from_slice(&0x1234u16.to_le_bytes());
    e.extend_from_slice(&0u32.to_le_bytes());
    e.extend_from_slice(&[1, 34, 1, 4]);
    e.extend_from_slice(&[0xA5, 34, 19, 120, 0x02]);
    e.extend_from_slice(&[0xEE, 0x91, 0xA3, 0x54, 0x4C, 0x99, 0x26, 0x0F, 0x50, 0x54]);
    e.extend_from_slice(&[0, 0, 0]);
    e.extend_from_slice(&[0x01; 16]);
    e.extend_from_slice(&[
        0x02, 0x3A, 0x80, 0x18, 0x71, 0x38, 0x2D, 0x40, 0x58, 0x2C, 0x45, 0x00, 0x54, 0xBE, 0x10,
        0x00, 0x00, 0x1E,
    ]);
    e.extend_from_slice(&text_descriptor(0xFC, name));
    e.extend_from_slice(&text_descriptor(0xFF, serial));
    e.extend_from_slice(&[0, 0, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    e.push(0);
    let sum = e.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    e.push(0u8.wrapping_sub(sum));
    assert_eq!(e.len(), 128);
    e
}

#[test]
fn edid_gives_model_and_serial_from_their_descriptors() {
    let id = EdidIdentity::parse(&edid("ZZQ", "Test Panel", "SN123")).expect("parses");
    assert_eq!(id.model.as_deref(), Some("Test Panel"));
    assert_eq!(id.serial.as_deref(), Some("SN123"));
    assert_eq!(id.make.as_deref(), Some("PNP(ZZQ)"), "an unregistered PNP id is named as one");
}

#[test]
fn edid_make_resolves_a_registered_pnp_id() {
    let id = EdidIdentity::parse(&edid("BOE", "x", "y")).expect("parses");
    let make = id.make.expect("a make");
    assert!(make.contains("BOE"), "{make}");
}

#[test]
fn a_truncated_edid_is_not_parsed() {
    assert_eq!(EdidIdentity::parse(&edid("ZZQ", "a", "b")[..64]), None);
    assert_eq!(EdidIdentity::parse(&[]), None);
}

#[test]
fn mode_specs_parse_with_and_without_refresh() {
    assert_eq!(parse_mode_spec("1920x1080"), Some((1920, 1080, None)));
    assert_eq!(parse_mode_spec(" 2560 x 1600 @ 165 "), Some((2560, 1600, Some(165_000))));
    assert_eq!(parse_mode_spec("1920x1080@59.94"), Some((1920, 1080, Some(59_940))));
    assert_eq!(parse_mode_spec("auto"), None);
    assert_eq!(parse_mode_spec("1920x1080@fast"), None);
}

fn m(width: u16, height: u16, refresh_mhz: u32, preferred: bool) -> ModeCandidate {
    ModeCandidate { width, height, refresh_mhz, preferred }
}

#[test]
fn auto_picks_the_preferred_mode_else_the_first() {
    let modes = [m(1280, 720, 60_000, false), m(1920, 1080, 60_008, true)];
    assert_eq!(select_mode(&modes, None), Some(1));
    let none_preferred = [m(1280, 720, 60_000, false), m(1920, 1080, 60_000, false)];
    assert_eq!(select_mode(&none_preferred, None), Some(0));
    assert_eq!(select_mode(&[], None), None);
}

#[test]
fn a_size_picks_preferred_then_the_fastest() {
    let modes = [
        m(1920, 1080, 60_000, false),
        m(1920, 1080, 144_000, false),
        m(2560, 1440, 59_951, true),
        m(2560, 1440, 120_000, false),
    ];
    assert_eq!(select_mode(&modes, Some((1920, 1080, None))), Some(1));
    assert_eq!(select_mode(&modes, Some((2560, 1440, None))), Some(2));
}

#[test]
fn a_refresh_matches_to_the_whole_hz() {
    let modes = [m(1920, 1080, 59_940, false), m(1920, 1080, 60_000, true), m(1920, 1080, 144_000, false)];
    assert_eq!(select_mode(&modes, Some((1920, 1080, Some(144_000)))), Some(2));
    assert_eq!(select_mode(&modes, Some((1920, 1080, Some(60_000)))), Some(1));
    assert_eq!(select_mode(&modes, Some((1920, 1080, Some(75_000)))), Some(1), "no 75 Hz: as WxH");
}

#[test]
fn an_unknown_size_falls_back_to_auto() {
    let modes = [m(1280, 720, 60_000, false), m(1920, 1080, 60_000, true)];
    assert_eq!(select_mode(&modes, Some((800, 600, None))), Some(1));
}
