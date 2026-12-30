use super::*;

#[test]
fn a_window_is_pictured_at_its_buffers_own_pixels() {
    assert_eq!(sharpness(1600.0, 800, 1.0), 2.0);
    assert_eq!(sharpness(1000.0, 800, 1.0), 1.25);
    // A small buffer stretched large still gives a picture of the window's size.
    assert_eq!(sharpness(400.0, 800, 1.0), 1.0);
}

#[test]
fn a_single_stretched_pixel_takes_the_screens_scale() {
    assert_eq!(sharpness(1.0, 800, 1.5), 1.5);
    assert_eq!(sharpness(1.0, 800, 0.5), 1.0);
}

#[test]
fn parts_land_on_whole_pixels() {
    assert_eq!(on_pixels([10.0, 3.0, 101.0, 0.2], 1.25), [13.0, 4.0, 126.0, 1.0]);
}
