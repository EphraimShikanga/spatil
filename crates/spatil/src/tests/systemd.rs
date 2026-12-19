use super::*;

const SHOWN: &str = "HOME=/home/u\nWAYLAND_DISPLAY=wayland-1\nXDG_CURRENT_DESKTOP=Hyprland\nDISPLAY=:0\nXCURSOR_THEME=$'Bibata Modern\\'s'\n";

#[test]
fn show_environment_is_read_per_name_and_absent_names_are_none() {
    let read = parse_show_environment(SHOWN, &["WAYLAND_DISPLAY", "XDG_SESSION_TYPE", "DISPLAY"]);
    assert_eq!(
        read,
        vec![
            ("WAYLAND_DISPLAY".to_string(), Some("wayland-1".to_string())),
            ("XDG_SESSION_TYPE".to_string(), None),
            ("DISPLAY".to_string(), Some(":0".to_string())),
        ]
    );
}

#[test]
fn a_name_that_prefixes_another_is_not_confused_with_it() {
    let read = parse_show_environment("WAYLAND_DISPLAY_X=1\n", &["WAYLAND_DISPLAY"]);
    assert_eq!(read, vec![("WAYLAND_DISPLAY".to_string(), None)]);
}

#[test]
fn quoted_values_are_unquoted() {
    let read = parse_show_environment(SHOWN, &["XCURSOR_THEME"]);
    assert_eq!(read[0].1.as_deref(), Some("Bibata Modern's"));
}

#[test]
fn restoring_puts_back_what_was_there_and_unsets_what_was_not() {
    let before = parse_show_environment(SHOWN, &["WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE", "XCURSOR_SIZE", "DISPLAY"]);
    let (set, unset) = restore_plan(&before);
    assert_eq!(set, ["WAYLAND_DISPLAY=wayland-1", "XDG_CURRENT_DESKTOP=Hyprland", "DISPLAY=:0"]);
    assert_eq!(unset, ["XDG_SESSION_TYPE", "XCURSOR_SIZE"]);
}

#[test]
fn with_no_other_session_restoring_unsets_everything() {
    let before = parse_show_environment("HOME=/home/u\n", &EXPORTED);
    let (set, unset) = restore_plan(&before);
    assert!(set.is_empty());
    assert_eq!(unset, EXPORTED);
}

#[test]
fn readiness_reaches_a_datagram_socket() {
    let dir = std::env::temp_dir().join(format!("spatil-notify-{}", std::process::id()));
    let _ = std::fs::remove_file(&dir);
    let listener = std::os::unix::net::UnixDatagram::bind(&dir).unwrap();
    send_notify(dir.to_str().unwrap(), b"READY=1").unwrap();
    let mut buf = [0u8; 16];
    let n = listener.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"READY=1");
    let _ = std::fs::remove_file(&dir);
}
