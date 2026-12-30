use super::*;

const SCREEN: (u32, u32) = (1920, 1080);

fn area(rect: [u32; 4]) -> Area {
    Area::new(SCREEN, Some(rect))
}

#[test]
fn it_starts_where_the_last_one_was_or_in_the_middle() {
    assert_eq!(area([10, 20, 30, 40]).rect, [10, 20, 30, 40]);
    assert_eq!(Area::new(SCREEN, None).rect, [480, 270, 960, 540]);
    // Of a larger screen, and nonsense.
    for last in [[1900, 0, 30, 40], [0, 0, 0, 40], [u32::MAX, 0, 2, 2]] {
        assert_eq!(area(last).rect, [480, 270, 960, 540]);
    }
}

#[test]
fn a_drag_draws_a_new_box_in_any_direction() {
    let mut a = Area::new(SCREEN, None);
    a.press([700.2, 500.9], 8.0);
    a.drag([600.5, 450.0], 4.0);
    assert_eq!(a.rect, [600, 450, 101, 51], "from inside the old one too, with both ends in it");
    a.drag([-50.0, 5000.0], 4.0);
    assert_eq!(a.rect, [0, 500, 701, 580], "no further than the screen");
    assert!(!a.release(), "a drag takes nothing yet");
}

#[test]
fn a_click_takes_the_area_and_one_beside_it_does_nothing() {
    let mut a = area([100, 100, 200, 200]);
    a.press([150.0, 150.0], 8.0);
    a.drag([152.0, 151.0], 4.0);
    assert!(a.release());
    a.press([900.0, 900.0], 8.0);
    assert!(!a.release());
    assert_eq!(a.rect, [100, 100, 200, 200]);
    assert!(!a.release(), "nothing is held any more");
}

#[test]
fn sides_and_corners_are_dragged() {
    let mut a = area([100, 100, 200, 200]);
    assert_eq!(a.sides_at([104.0, 297.0], 8.0), Sides { left: true, bottom: true, ..Default::default() });
    assert_eq!(a.sides_at([200.0, 95.0], 8.0), Sides { top: true, ..Default::default() });
    assert_eq!(a.sides_at([200.0, 80.0], 8.0), Sides::default());
    a.press([299.0, 200.0], 8.0);
    a.drag([400.0, 900.0], 4.0);
    assert_eq!(a.rect, [100, 100, 300, 200], "only that side");
    a.drag([50.0, 200.0], 4.0);
    assert_eq!(a.rect, [100, 100, 1, 200], "never past the other");
}

#[test]
fn arrows_move_it_and_change_its_size() {
    let mut a = area([5, 100, 200, 200]);
    a.arrow(Arrow::Left, false, false);
    assert_eq!(a.rect, [0, 100, 200, 200]);
    a.arrow(Arrow::Down, false, true);
    assert_eq!(a.rect, [0, 101, 200, 200]);
    a.arrow(Arrow::Right, true, false);
    a.arrow(Arrow::Up, true, true);
    assert_eq!(a.rect, [0, 101, 210, 199]);
    for _ in 0..200 {
        a.arrow(Arrow::Right, true, false);
        a.arrow(Arrow::Up, true, false);
    }
    assert_eq!(a.rect, [0, 101, 1920, 1]);
}
