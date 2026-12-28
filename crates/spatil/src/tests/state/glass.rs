use super::*;

#[test]
fn an_app_with_no_limits_fills_its_tile() {
    assert_eq!(fit((952, 1064), (0, 0), (0, 0)), Fit { size: (952, 1064), grows: true });
    assert_eq!(fit((952, 1064), (300, 200), (2000, 2000)), Fit { size: (952, 1064), grows: true });
}

#[test]
fn an_app_that_cannot_grow_keeps_its_size() {
    assert_eq!(fit((952, 1064), (400, 500), (400, 500)), Fit { size: (400, 500), grows: false });
    assert_eq!(fit((952, 1064), (0, 0), (0, 500)), Fit { size: (952, 500), grows: false });
}

#[test]
fn an_app_too_large_for_its_tile_is_asked_for_no_less_than_it_can_be() {
    assert_eq!(fit((952, 528), (1200, 600), (0, 0)), Fit { size: (1200, 600), grows: true });
}

#[test]
fn an_edge_lands_on_a_whole_pixel_of_the_screen() {
    assert_eq!(on_a_pixel(10.3, 1.0), 10.0);
    assert_eq!(on_a_pixel(10.3, 2.0), 10.5);
    for tenth in 0..40 {
        let pixels = on_a_pixel(tenth as f64 / 10.0, 1.25) * 1.25;
        assert!((pixels - pixels.round()).abs() < 1e-9);
    }
}
