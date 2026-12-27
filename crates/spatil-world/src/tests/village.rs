use super::*;

type Town = Villages<u32>;

const HERE: Square = Square { at: [0.0, 0.0], heading: 0.0 };

fn at(village: u32, building: u32, floor: u8, place: u8) -> Address {
    Address { village, building, floor, place }
}

fn land(square: Square) -> Destination {
    Destination::Land { square, floor: 0, number: None }
}

fn far(x: f32) -> Square {
    Square { at: [x, 0.0], ..HERE }
}

/// `count` windows, numbered from 1, each opened from the last one's place.
fn opened(count: u32, floors: &[u8]) -> Town {
    let mut town = Town::default();
    let mut near = town.settle(1, land(HERE)).unwrap();
    for window in 2..=count {
        near = town.settle(window, Destination::Place(town.next_free(near, floors))).unwrap();
    }
    town
}

fn addresses(town: &Town) -> Vec<Address> {
    let mut all: Vec<Address> = town.windows().iter().map(|(_, a)| *a).collect();
    all.sort_by_key(|a| (a.village, a.building, a.floor, a.place));
    all
}

fn check(town: &Town) {
    let all = addresses(town);
    let mut unique = all.clone();
    unique.dedup();
    assert_eq!(all, unique, "one window to a place");
    assert!(all.iter().all(|a| town.square_of(*a).is_some()), "every window is on a square");
    let squares: Vec<Square> = town.villages().iter().flat_map(|v| v.squares.clone()).collect();
    for (i, a) in squares.iter().enumerate() {
        assert!(squares[i + 1..].iter().all(|b| a.distance(b.at) >= APART - 1e-4), "squares keep their distance");
    }
    for village in town.villages() {
        assert!(village.name.is_some() || !town.buildings(village.number).is_empty(), "no unnamed empty village");
    }
}

#[test]
fn a_floor_fills_from_the_middle_then_right_then_left_then_next_door() {
    let town = opened(5, &[0]);
    let places: Vec<_> = (1..=5).map(|w| town.address_of(w).unwrap()).collect();
    assert_eq!(places, [at(1, 1, 0, 1), at(1, 1, 0, 2), at(1, 1, 0, 0), at(1, 2, 0, 1), at(1, 2, 0, 2)]);
}

#[test]
fn upper_floors_fill_only_when_asked_for() {
    assert!(opened(40, &[0]).windows().iter().all(|(_, a)| a.floor == 0));
    let town = opened(7, &[1, 0]);
    let floors: Vec<u8> = (2..=7).map(|w| town.address_of(w).unwrap().floor).collect();
    assert_eq!(floors, [1, 1, 1, 0, 0, 1], "upstairs, then the ground, then next door");
    assert_eq!(town.address_of(7).unwrap().building, 2);
}

#[test]
fn next_door_is_right_then_left_then_across_then_another_square() {
    let town = opened(13, &[0]);
    let mut next = town.clone();
    let near = at(1, 2, 0, 1);
    for window in 1..=13 {
        if town.address_of(window).unwrap().building != 2 {
            next.close(window);
        }
    }
    let order: Vec<u32> = (0..10)
        .map(|i| next.settle(100 + i, Destination::Place(next.next_free(near, &[0]))).unwrap().building)
        .collect();
    assert_eq!(order, [3, 3, 3, 1, 1, 1, 4, 4, 4, 5]);
    assert_eq!(next.village(1).unwrap().squares.len(), 2);
    check(&next);
}

#[test]
fn a_gap_is_filled_before_anything_new_is_built() {
    let mut town = opened(4, &[0]);
    town.close(2);
    assert_eq!(town.next_free(at(1, 1, 0, 1), &[0]), at(1, 1, 0, 2));
    let mut full = opened(4, &[0]);
    full.close(4);
    full.settle(9, Destination::Place(at(1, 4, 0, 1)));
    assert_eq!(full.next_free(at(1, 1, 0, 1), &[0]), at(1, 4, 0, 2), "a building that stands beats a new one");
}

#[test]
fn closing_moves_nothing_else_whatever_the_order() {
    let mut seed = 7u32;
    let mut random = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) % n
    };
    for _ in 0..200 {
        let mut town = opened(1 + random(14), &[0, 1]);
        while !town.windows().is_empty() {
            let (gone, was) = town.windows()[random(town.windows().len() as u32) as usize];
            let before = town.clone();
            town.close(gone);
            assert!(town.at(was).is_none());
            for (w, a) in before.windows().iter().filter(|(w, _)| *w != gone) {
                assert_eq!(town.address_of(*w), Some(*a));
                assert_eq!(town.square_of(*a), before.square_of(*a));
            }
            check(&town);
        }
        assert!(town.villages().is_empty());
    }
}

#[test]
fn a_named_village_outlives_its_windows() {
    let mut town = opened(1, &[0]);
    assert!(town.rename(1, " Work "));
    town.close(1);
    assert_eq!(town.village(1).unwrap().name(), "Work");
    assert_eq!(town.next_free(at(1, 1, 0, 1), &[0]), at(1, 1, 0, 1));
    assert!(town.rename(1, ""));
    assert!(town.villages().is_empty());
    assert!(!town.rename(1, "Gone"));
}

#[test]
fn a_new_village_keeps_clear_of_the_others() {
    let mut town = opened(1, &[0]);
    let second = town.settle(2, land(far(1.0))).unwrap();
    assert_eq!(second, at(2, 1, 0, 1));
    check(&town);
    let moved = town.village(2).unwrap().squares[0].distance([1.0, 0.0]);
    assert!(moved < APART, "no further than it must: {moved}");
    town.settle(3, land(far(9.0)));
    assert_eq!(town.village(3).unwrap().squares[0], far(9.0), "with room, exactly where you put it");
}

#[test]
fn moving_the_only_window_away_takes_its_village_along() {
    let mut town = opened(1, &[0]);
    assert_eq!(town.settle(1, land(far(5.0))), Some(at(1, 1, 0, 1)));
    assert_eq!(town.villages().len(), 1);
    assert_eq!(town.village(1).unwrap().squares[0], far(5.0));
}

#[test]
fn a_taken_place_swaps() {
    let mut town = opened(3, &[0]);
    town.settle(1, Destination::Place(at(1, 1, 0, 2)));
    assert_eq!(town.address_of(1), Some(at(1, 1, 0, 2)));
    assert_eq!(town.address_of(2), Some(at(1, 1, 0, 1)));
    assert_eq!(town.address_of(3), Some(at(1, 1, 0, 0)));
    town.settle(9, Destination::Place(at(1, 1, 0, 2)));
    assert_eq!(town.address_of(9), Some(at(1, 1, 0, 2)));
    assert_eq!(town.address_of(1).unwrap().building, 2, "with nowhere to swap to, the next free place");
    check(&town);
}

#[test]
fn a_place_that_does_not_exist_changes_nothing() {
    let mut town = opened(2, &[0]);
    let before = town.clone();
    for nowhere in [at(2, 1, 0, 0), at(1, 0, 0, 0), at(1, 1, 3, 0), at(1, 1, 0, 3), at(1, 9, 0, 0)] {
        assert_eq!(town.settle(1, Destination::Place(nowhere)), None);
        assert_eq!(town, before);
    }
    assert_eq!(town.settle(1, Destination::Land { square: far(5.0), floor: 0, number: Some(1) }), None);
    assert_eq!(town, before);
    assert!(town.settle(1, Destination::Place(at(1, 5, 2, 0))).is_some());
    check(&town);
}

#[test]
fn a_step_goes_along_the_floor_and_round_the_square() {
    let town = opened(2, &[0]);
    let mut a = at(1, 1, 1, 0);
    let mut seen = Vec::new();
    for _ in 0..12 {
        seen.push((a.building, a.place));
        let next = town.step(a, Direction::Right).unwrap();
        assert_eq!(town.step(next, Direction::Left), Some(a));
        a = next;
    }
    assert_eq!(a, at(1, 1, 1, 0));
    seen.dedup();
    assert_eq!(seen.len(), 12);
    assert_eq!(town.step(a, Direction::Up), Some(at(1, 1, 2, 0)));
    assert_eq!(town.step(at(1, 1, 2, 0), Direction::Up), None);
    assert_eq!(town.step(at(1, 1, 0, 0), Direction::Down), None);
}

#[test]
fn neighbours() {
    let mut town = opened(6, &[0]);
    let to = |town: &Town, w: u32, d: Direction| town.neighbour(town.address_of(w).unwrap(), d, |_| true);
    assert_eq!(to(&town, 1, Direction::Right), Some(2));
    assert_eq!(to(&town, 1, Direction::Left), Some(3));
    assert_eq!(to(&town, 2, Direction::Right), Some(6), "the next building's left place");
    assert_eq!(to(&town, 6, Direction::Left), Some(2));
    assert_eq!(to(&town, 5, Direction::Right), None, "not the long way round");
    assert_eq!(to(&town, 3, Direction::Left), None);
    assert_eq!(to(&town, 1, Direction::Up), None);

    town.settle(7, Destination::Place(at(1, 1, 2, 0)));
    assert_eq!(to(&town, 1, Direction::Up), Some(7), "the nearest on the next floor with a window");
    assert_eq!(to(&town, 7, Direction::Down), Some(3));
    assert_eq!(to(&town, 7, Direction::Right), Some(1), "any floor when this one has nobody");
    town.settle(8, Destination::Place(at(1, 3, 2, 1)));
    assert_eq!(to(&town, 7, Direction::Right), Some(8), "this floor first, across buildings");
}

#[test]
fn neighbours_reach_another_square() {
    let town = opened(13, &[0]);
    let corner = town.at(at(1, 4, 0, 2)).unwrap();
    let beyond = town.at(at(1, 5, 0, 1)).unwrap();
    assert_eq!(town.neighbour(town.address_of(corner).unwrap(), Direction::Right, |_| true), Some(beyond));
    assert_eq!(town.neighbour(town.address_of(beyond).unwrap(), Direction::Left, |_| true), Some(corner));
}

#[test]
fn you_are_in_the_nearest_village_within_reach() {
    let mut town = opened(1, &[0]);
    town.settle(2, land(far(4.0)));
    assert_eq!(town.standing_in([1.9, 0.0]), Some(1));
    assert_eq!(town.standing_in([2.1, 0.0]), Some(2));
    assert_eq!(town.standing_in([-REACH - 0.01, 0.0]), None);
}

#[test]
fn villages_are_offered_by_last_visit() {
    let mut town = opened(1, &[0]);
    for (window, x) in [(2, 5.0), (3, 10.0), (4, 15.0)] {
        town.settle(window, land(far(x)));
    }
    for number in [1, 3, 2] {
        town.visit(number);
    }
    assert_eq!(town.by_last_visit(Some(2)), [3, 1, 4, 2]);
    assert_eq!(town.by_last_visit(None), [2, 3, 1, 4]);
    town.close(3);
    assert_eq!(town.by_last_visit(Some(2)), [1, 4, 2]);
}
