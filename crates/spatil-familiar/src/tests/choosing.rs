use super::*;

const SCREEN: [f32; 4] = [0.0, 0.0, 1000.0, 700.0];

#[test]
fn an_areas_size_stands_where_there_is_room() {
    let label = [80.0, 30.0];
    assert_eq!(size_spot([400.0, 200.0, 200.0, 100.0], label, SCREEN), [460.0, 312.0]);
    // At the bottom of the screen: over it.
    assert_eq!(size_spot([400.0, 500.0, 200.0, 200.0], label, SCREEN)[1], 458.0);
    // From top to bottom: inside.
    assert_eq!(size_spot([400.0, 0.0, 200.0, 700.0], label, SCREEN)[1], 658.0);
}

#[test]
fn an_areas_size_stays_on_the_screen() {
    let label = [80.0, 30.0];
    assert_eq!(size_spot([0.0, 200.0, 10.0, 10.0], label, SCREEN)[0], 12.0);
    assert_eq!(size_spot([990.0, 200.0, 10.0, 10.0], label, SCREEN)[0], 908.0);
}

#[test]
fn the_keys_keep_out_of_the_way_of_the_area() {
    let size = [600.0, 48.0];
    assert_eq!(keys_spot(size, SCREEN, None), [200.0, 612.0]);
    assert_eq!(keys_spot(size, SCREEN, Some([300.0, 100.0, 200.0, 200.0])), [200.0, 612.0]);
    assert_eq!(keys_spot(size, SCREEN, Some([300.0, 500.0, 200.0, 190.0])), [200.0, 40.0]);
    // Its size would stand there.
    assert_eq!(keys_spot(size, SCREEN, Some([300.0, 400.0, 200.0, 190.0])), [200.0, 40.0]);
    // Beside it, there is room.
    assert_eq!(keys_spot(size, SCREEN, Some([820.0, 500.0, 100.0, 190.0])), [200.0, 612.0]);
    // Nowhere is free: where they always are.
    assert_eq!(keys_spot(size, SCREEN, Some([0.0, 0.0, 1000.0, 700.0])), [200.0, 612.0]);
}
