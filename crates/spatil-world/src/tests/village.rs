use super::*;

type Town = Villages<u32>;

const HERE: Square = Square { at: [0.0, 0.0], heading: 0.0 };

fn at(village: u32, building: u32, floor: u8, place: u8) -> Address {
    Address { village, building, floor, place }
}

/// Puts a window there and says where it ended up.
fn put(town: &mut Town, window: u32, to: Destination<u32>) -> Address {
    assert!(town.settle(window, to), "{to:?}");
    town.address_of(window).expect("in a village")
}

fn found(town: &mut Town, window: u32, square: Square) -> Address {
    let number = town.free_number();
    put(town, window, Destination::Village { number, square, floor: 0 })
}

fn alone(x: f32, z: f32) -> Stand {
    Stand { at: [x, z], heading: 0.0, floor: 0 }
}

fn far(x: f32) -> Square {
    Square { at: [x, 0.0], ..HERE }
}

/// `count` windows, numbered from 1, each opened from the last one's place.
fn opened(count: u32, floors: &[u8]) -> Town {
    let mut town = Town::default();
    let mut near = found(&mut town, 1, HERE);
    for window in 2..=count {
        near = town.next_free(near, floors);
        put(&mut town, window, Destination::Place(near));
    }
    town
}

fn addresses(town: &Town) -> Vec<Address> {
    let mut all: Vec<Address> = town.windows().iter().map(|(_, a)| *a).collect();
    all.sort_by_key(|a| (a.village, a.building, a.floor, a.place));
    all
}

pub(crate) fn check(town: &Town) {
    let all = addresses(town);
    let mut unique = all.clone();
    unique.dedup();
    assert_eq!(all, unique, "one window to a place");
    let everyone = town.everyone();
    assert!(everyone.iter().enumerate().all(|(i, w)| !everyone[i + 1..].contains(w)), "no window in two places");
    assert!(all.iter().all(|a| town.square_of(*a).is_some()), "every window is on a square");
    let squares: Vec<Square> = town.villages().iter().flat_map(|v| v.squares.clone()).collect();
    for (i, a) in squares.iter().enumerate() {
        assert!(squares[i + 1..].iter().all(|b| a.distance(b.at) >= APART - 1e-3), "squares keep their distance");
    }
    for (i, (_, a)) in town.alone().iter().enumerate() {
        assert!(squares.iter().all(|s| s.distance(a.at) >= CLEAR - 1e-3), "none on its own inside a circle");
        assert!(town.alone()[i + 1..].iter().all(|(_, b)| apart(a.at, b.at) >= ROOM - 1e-3), "nor on another");
    }
    let mut numbers: Vec<u32> = town.villages().iter().map(|v| v.number).collect();
    numbers.dedup();
    assert_eq!(numbers.len(), town.villages().len(), "a number each");
    for village in town.villages() {
        assert!((village.named && !village.leaving) || !town.buildings(village.number).is_empty(), "no unnamed empty village");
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
        .map(|i| {
            let to = next.next_free(near, &[0]);
            put(&mut next, 100 + i, Destination::Place(to)).building
        })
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
    let second = found(&mut town, 2, far(1.0));
    assert_eq!(second, at(2, 1, 0, 1));
    check(&town);
    let moved = town.village(2).unwrap().squares[0].distance([1.0, 0.0]);
    assert!(moved < APART + 0.1, "no further than it must: {moved}");
    found(&mut town, 3, far(9.0));
    assert_eq!(town.village(3).unwrap().squares[0], far(9.0), "with room, exactly where you put it");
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
        assert!(!town.settle(1, Destination::Place(nowhere)));
        assert_eq!(town, before);
    }
    assert!(!town.settle(1, Destination::Village { square: far(5.0), floor: 0, number: 1 }));
    assert!(!town.settle(1, Destination::Together { with: 2, square: far(5.0), floor: 0, place: 0 }), "2 is not on its own");
    assert_eq!(town, before);
    assert!(town.settle(1, Destination::Place(at(1, 5, 2, 0))));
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
    found(&mut town, 2, far(4.0));
    assert_eq!(town.standing_in([1.9, 0.0]), Some(1));
    assert_eq!(town.standing_in([2.1, 0.0]), Some(2));
    assert_eq!(town.standing_in([-REACH - 0.01, 0.0]), None);
}

#[test]
fn villages_are_offered_by_last_visit() {
    let mut town = opened(1, &[0]);
    for (window, x) in [(2, 5.0), (3, 10.0), (4, 15.0)] {
        found(&mut town, window, far(x));
    }
    for number in [1, 3, 2] {
        town.visit(number);
    }
    assert_eq!(town.by_last_visit(Some(2)), [3, 1, 4, 2]);
    assert_eq!(town.by_last_visit(None), [2, 3, 1, 4]);
    town.close(3);
    assert_eq!(town.by_last_visit(Some(2)), [1, 4, 2]);
}

#[test]
fn the_default_name_is_the_lowest_free_number() {
    let mut town = opened(1, &[0]);
    found(&mut town, 2, far(5.0));
    found(&mut town, 3, far(10.0));
    assert_eq!(town.village(2).unwrap().name(), "Workspace 2");
    town.close(2);
    assert_eq!(found(&mut town, 4, far(15.0)).village, 2);
    town.rename(2, "Mail");
    assert_eq!((town.village(2).unwrap().name().as_str(), town.village(2).unwrap().named), ("Mail", true));
    town.rename(2, "  ");
    assert_eq!((town.village(2).unwrap().name().as_str(), town.village(2).unwrap().named), ("Workspace 2", false));
}

#[test]
fn a_window_on_its_own_is_in_no_village() {
    let mut town = Town::default();
    assert!(town.settle(1, Destination::Alone(alone(0.0, 0.0))));
    assert!(town.villages().is_empty() && town.windows().is_empty());
    assert_eq!((town.stand_of(1), town.address_of(1)), (Some(alone(0.0, 0.0)), None));
    assert_eq!(town.standing_in([0.0, 0.0]), None);
    town.close(1);
    assert_eq!(town, Town::default());
}

#[test]
fn one_on_its_own_keeps_out_of_circles_and_off_others() {
    let mut town = opened(2, &[0]);
    let before = town.clone();
    for (window, at) in [(5, [0.0, 0.0]), (6, [0.9, 0.4]), (7, [0.0, -1.0]), (8, [3.0, 0.0]), (9, [3.0, 0.1])] {
        assert!(town.settle(window, Destination::Alone(Stand { at, heading: 1.0, floor: 0 })));
        check(&town);
    }
    assert_eq!(town.stand_of(8).unwrap().at, [3.0, 0.0], "with room, exactly where you put it");
    assert_eq!(town.windows(), before.windows());
    assert_eq!(town.villages(), before.villages());
}

#[test]
fn a_new_square_keeps_clear_of_those_on_their_own() {
    let mut town = opened(12, &[0]);
    for (window, at) in [(20, [0.0, -2.4]), (21, [2.4, 0.0]), (22, [0.0, 2.4]), (23, [-2.4, 0.0])] {
        town.settle(window, Destination::Alone(Stand { at, heading: 0.0, floor: 0 }));
    }
    let stands = town.alone().to_vec();
    let to = town.next_free(at(1, 1, 0, 1), &[0]);
    assert_eq!(put(&mut town, 13, Destination::Place(to)).building, 5);
    assert_eq!(town.alone(), stands, "they stay");
    check(&town);
}

#[test]
fn two_on_their_own_become_a_village() {
    let mut town = Town::default();
    town.settle(1, Destination::Alone(alone(0.0, -1.0)));
    town.settle(2, Destination::Alone(alone(3.0, 0.0)));
    assert!(town.settle(2, Destination::Together { with: 1, square: HERE, floor: 0, place: 2 }));
    assert_eq!((town.address_of(1), town.address_of(2)), (Some(at(1, 1, 0, 1)), Some(at(1, 1, 0, 2))));
    assert!(town.alone().is_empty());
    let kept = town.village(1).unwrap().squares[0].spot(at(1, 1, 0, 1));
    assert!(apart(kept, [0.0, -1.0]) < 1e-5, "the first stays where it was");
    check(&town);
}

#[test]
fn leaving_keeps_the_village_until_the_last() {
    let mut town = opened(2, &[0]);
    town.settle(1, Destination::Alone(alone(0.0, 2.0)));
    assert_eq!(town.address_of(2), Some(at(1, 1, 0, 2)), "the other stays where it is");
    check(&town);
    town.settle(2, Destination::Alone(alone(0.0, -2.0)));
    assert!(town.villages().is_empty());
    check(&town);
}

#[test]
fn deleting() {
    let mut town = opened(2, &[0]);
    town.rename(1, "Work");
    assert!(town.delete(1));
    assert_eq!(town.in_village(1), [1, 2], "it waits for its windows");
    town.close(1);
    assert_eq!(town.village(1).unwrap().name(), "Work", "one that stays keeps it");
    town.close(2);
    assert!(town.villages().is_empty(), "though it was named");

    let mut town = opened(2, &[0]);
    town.rename(1, "Work");
    town.delete(1);
    town.close(1);
    put(&mut town, 5, Destination::Place(at(1, 1, 0, 0)));
    town.close(5);
    town.close(2);
    assert_eq!(town.villages().len(), 1, "a new window keeps it");
    assert!(town.delete(1), "an empty one goes at once");
    assert!(town.villages().is_empty());
    assert!(!town.delete(1));
}

#[test]
fn a_village_moves_whole() {
    let mut town = opened(14, &[0]);
    found(&mut town, 50, far(12.0));
    let (windows, middle) = (town.windows().to_vec(), town.core(1).unwrap());
    let shape = |town: &Town| town.village(1).unwrap().squares[0].distance(town.village(1).unwrap().squares[1].at);
    let before = shape(&town);
    let squares = town.turned(1, [-8.0, 3.0], 1.2);
    assert!(town.move_village(1, &squares));
    assert_eq!(town.windows(), windows, "no address changes");
    assert!((shape(&town) - before).abs() < 1e-4, "its squares keep their shape");
    assert!(apart(town.core(1).unwrap(), [-8.0, 3.0]) < 1e-4 && middle != [-8.0, 3.0], "its windows are around that spot");
    let front = at(1, 1, 0, 1);
    assert!((town.square_of(front).unwrap().heading_to(front) - 1.2).abs() < 1e-5, "turned to face you");

    town.move_village(1, &town.turned(1, [12.0, 0.0], 0.0));
    assert!((shape(&town) - before).abs() < 1e-4);
    assert_eq!(town.village(2).unwrap().squares[0], far(12.0), "the one in the way stays");
    check(&town);
}

#[test]
fn a_village_without_a_first_building_still_faces_you() {
    let mut town = opened(5, &[0]);
    for window in 1..=3 {
        town.close(window);
    }
    assert_eq!(town.buildings(1), [2]);
    town.move_village(1, &town.turned(1, [4.0, 4.0], 0.5));
    let front = at(1, 2, 0, 1);
    assert!((town.square_of(front).unwrap().heading_to(front) - 0.5).abs() < 1e-5);
}

/// Two villages far apart: windows from 1 in the first and from 101 in the second.
fn two(first: u32, second: u32) -> Town {
    let mut town = opened(first, &[0]);
    let mut near = found(&mut town, 101, far(20.0));
    for window in 102..=100 + second {
        near = town.next_free(near, &[0]);
        put(&mut town, window, Destination::Place(near));
    }
    town
}

#[test]
fn joining_two_of_every_size() {
    for first in 1..=26 {
        for second in 1..=14 {
            let mut town = two(first, second);
            let stayed = town.windows()[..first as usize].to_vec();
            let squares = town.village(1).unwrap().squares.clone();
            assert!(town.join(1, 2, [0.0, 0.0]));
            check(&town);
            assert_eq!(town.windows().len() as u32, first + second);
            assert!(stayed.iter().all(|(w, a)| town.address_of(*w) == Some(*a)), "those that stayed don't move");
            assert_eq!(town.village(1).unwrap().squares[..squares.len()], squares, "nor their squares");
            assert_eq!(town.villages().len(), 1);
        }
    }
}

#[test]
fn joining_fills_the_nearest_building_or_stands_next_door() {
    let mut town = two(1, 2);
    town.join(1, 2, [0.0, 0.0]);
    assert_eq!(town.address_of(101), Some(at(1, 1, 0, 0)), "in the order they stood");
    assert_eq!(town.address_of(102), Some(at(1, 1, 0, 2)));

    let mut town = two(2, 2);
    let theirs = [town.address_of(101).unwrap(), town.address_of(102).unwrap()];
    town.join(1, 2, [0.0, 0.0]);
    let now = [town.address_of(101).unwrap(), town.address_of(102).unwrap()];
    assert_eq!(now.map(|a| (a.building, a.place)), [(2, theirs[0].place), (2, theirs[1].place)], "whole, next door");

    let mut town = two(4, 1);
    town.join(1, 2, [1.0, 0.0]);
    assert_eq!(town.address_of(101), Some(at(1, 2, 0, 2)), "the building nearest to where it was let go");

    let mut town = two(3, 1);
    town.settle(101, Destination::Place(at(2, 1, 1, 1)));
    town.join(1, 2, [0.0, 0.0]);
    assert_eq!(town.address_of(101), Some(at(1, 1, 1, 1)), "on the floor it had");
}

#[test]
fn names_after_joining() {
    let mut town = two(1, 1);
    town.join(1, 2, [0.0, 0.0]);
    let village = town.village(1).unwrap();
    assert_eq!((village.name().as_str(), village.named), ("Workspace 1_Workspace 2", false));
    town.close(1);
    town.close(101);
    assert!(town.villages().is_empty(), "nobody named it");

    let mut town = two(1, 1);
    town.rename(1, "Work");
    town.rename(2, "Music");
    assert!(town.join(2, 1, [20.0, 0.0]));
    let village = town.village(2).unwrap();
    assert_eq!((village.name().as_str(), village.named), ("Music_Work", true), "the one that stayed is first");
    assert!(!town.join(2, 2, [0.0, 0.0]) && !town.join(2, 9, [0.0, 0.0]));
    town.rename(2, "");
    assert_eq!(town.village(2).unwrap().name(), "Workspace 2");
}

#[test]
fn it_can_be_written_down() {
    let mut town = two(2, 5);
    town.rename(2, "Mail");
    town.settle(7, Destination::Alone(alone(5.0, 5.0)));
    let text = serde_json::to_string(&town).unwrap();
    assert_eq!(serde_json::from_str::<Town>(&text).unwrap(), town);
}
