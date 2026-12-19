use super::*;

#[test]
fn the_configured_socket_comes_first_then_the_next_free_spatil_n() {
    let names = socket_candidates("spatil-0");
    assert_eq!(&names[..3], ["spatil-0", "spatil-1", "spatil-2"]);
    assert_eq!(names.last().map(String::as_str), Some("spatil-32"));
    assert_eq!(names.len(), 33);
}

#[test]
fn a_configured_spatil_n_is_not_tried_twice() {
    let names = socket_candidates("spatil-3");
    assert_eq!(names[0], "spatil-3");
    assert_eq!(names.iter().filter(|n| *n == "spatil-3").count(), 1);
    assert_eq!(&names[1..4], ["spatil-1", "spatil-2", "spatil-4"]);
}

#[test]
fn a_custom_name_falls_back_to_spatil_n() {
    let names = socket_candidates("spatil-test-42");
    assert_eq!(&names[..2], ["spatil-test-42", "spatil-1"]);
}

#[test]
fn a_busy_seat_or_display_is_named_in_one_line() {
    let seat = drm::no_session(&"Device or resource busy");
    assert!(seat.contains("another compositor already controls this seat"), "{seat}");
    let gpu = drm::display_busy("taking DRM master on", std::path::Path::new("/dev/dri/card1"), &"Permission denied");
    assert!(gpu.contains("/dev/dri/card1") && gpu.contains("another compositor holds the display"), "{gpu}");
    assert!(!seat.contains('\n') && !gpu.contains('\n'));
}
