use super::*;

/// Origin, right, far-right, up, left: one id per entry of `COORDS`.
const IDS: [u32; 5] = [1, 2, 3, 4, 5];

fn at(ids: &[u32], coords: &[(f32, f32)]) -> Vec<(u32, (f32, f32))> {
    ids[1..].iter().copied().zip(coords[1..].iter().copied()).collect()
}

const COORDS: [(f32, f32); 5] =
    [(0.0, 0.0), (1.0, 0.0), (5.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];

#[test]
fn picks_the_nearest_window_on_the_requested_axis() {
    let e = IDS;
    let candidates = at(&e, &COORDS);
    assert_eq!(pick_in_direction(COORDS[0], &candidates, Direction::Right), Some(e[1]));
    assert_eq!(pick_in_direction(COORDS[0], &candidates, Direction::Up), Some(e[3]));
    assert_eq!(pick_in_direction(COORDS[0], &candidates, Direction::Left), Some(e[4]));
}

#[test]
fn straight_ahead_beats_nearer_but_off_axis() {
    let (ahead, sideways) = (6, 7);
    // `sideways` is closer in a straight line but almost 45 degrees off.
    let candidates = [(ahead, (3.0, 0.0)), (sideways, (1.4, 1.4))];
    assert_eq!(pick_in_direction((0.0, 0.0), &candidates, Direction::Right), Some(ahead));
}

#[test]
fn wraps_around_when_nothing_lies_that_way() {
    let e = IDS;
    // Everything is to the right of the far-right window, so going right from
    // it wraps to the furthest window the other way rather than dead-ending.
    let candidates: Vec<_> = [0, 1, 3, 4]
        .iter()
        .map(|&i| (e[i], COORDS[i]))
        .collect();
    assert_eq!(pick_in_direction(COORDS[2], &candidates, Direction::Right), Some(e[4]));
}

#[test]
fn an_empty_scene_has_nothing_to_focus() {
    assert_eq!(pick_in_direction::<u32>((0.0, 0.0), &[], Direction::Left), None);
}
