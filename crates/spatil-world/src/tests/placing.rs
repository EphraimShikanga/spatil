use super::*;
use crate::village::{CLEAR, TURN};

type Town = Villages<u32>;

const JOINS: f32 = 0.6 * WIDTH;
const LEAVES: f32 = 1.1 * WIDTH;
const MEETS: f32 = 1.0 * WIDTH;
const PARTS: f32 = 1.4 * WIDTH;

fn usual() -> Distances {
    Distances::default()
}

const HERE: Square = Square { at: [0.0, 0.0], heading: 0.0 };

fn at(village: u32, building: u32, floor: u8, place: u8) -> Address {
    Address { village, building, floor, place }
}

fn alone(x: f32, z: f32) -> Stand {
    Stand { at: [x, z], heading: 0.0, floor: 0 }
}

/// A village round the origin with these places of its first building taken, by 1, 2 and so on.
fn village(places: &[u8]) -> Town {
    let mut town = Town::default();
    for (i, place) in places.iter().enumerate() {
        if i == 0 {
            town.settle(1, Destination::Village { number: 1, square: HERE, floor: 0 });
        }
        town.settle(i as u32 + 1, Destination::Place(at(1, 1, 0, *place)));
    }
    town
}

/// Lets go of `window` where it is held; checks that nothing else moved.
fn let_go(town: &mut Town, window: u32, to: Destination<u32>) {
    let before = town.clone();
    assert!(town.settle(window, to));
    let with = if let Destination::Together { with, .. } = to { Some(with) } else { None };
    for other in before.everyone().into_iter().filter(|w| *w != window && Some(*w) != with) {
        assert_eq!((town.address_of(other), town.stand_of(other)), (before.address_of(other), before.stand_of(other)));
    }
}

#[test]
fn a_place_is_as_wide_as_the_turn_makes_it() {
    assert!((WIDTH - 2.0 * (TURN / 2.0).tan()).abs() < 1e-4);
}

#[test]
fn joins_near_a_place_and_leaves_further_out() {
    let mut town = village(&[1]);
    town.settle(9, Destination::Alone(alone(0.0, -3.0)));
    let from = |away: f32| [0.0, -1.0 - away];
    let mut was = None;
    let mut joined = Vec::new();
    let steps: Vec<f32> = (0..=100).map(|i| 1.0 - i as f32 * 0.01).collect();
    for away in steps.iter().chain(steps.iter().rev()) {
        let to = town.put_down(9, from(*away), 0, 0.0, was.as_ref(), &usual());
        joined.push((*away, matches!(to, Destination::Place(_))));
        was = Some(to);
    }
    let changes: Vec<f32> = joined.windows(2).filter(|w| w[0].1 != w[1].1).map(|w| w[1].0).collect();
    assert_eq!(changes.len(), 2, "in once and out once: {changes:?}");
    assert!((changes[0] - JOINS).abs() < 0.02 && (changes[1] - LEAVES).abs() < 0.02, "{changes:?}");
}

#[test]
fn trembling_at_an_edge_does_not_flicker() {
    let mut town = village(&[1]);
    town.settle(9, Destination::Alone(alone(0.0, -3.0)));
    town.settle(8, Destination::Alone(alone(6.0, 0.0)));
    let cases = [([0.0, -1.0 - JOINS], [0.0, 0.01]), ([0.0, -1.0 - LEAVES], [0.0, 0.01]), ([6.0 + MEETS, 0.0], [0.01, 0.0]), ([6.0 + PARTS, 0.0], [0.01, 0.0])];
    for (edge, by) in cases {
        for start_in in [true, false] {
            let near = if edge[0] > 1.0 { [6.2, 0.0] } else { [0.0, -1.0] };
            let mut was = start_in.then(|| town.put_down(9, near, 0, 0.0, None, &usual()));
            let mut changes = 0;
            for i in 0..50 {
                let by = if i % 2 == 0 { by } else { by.map(|v| -v) };
                let to = town.put_down(9, [edge[0] + by[0], edge[1] + by[1]], 0, 0.0, was.as_ref(), &usual());
                let on_its_own = |d: &Destination<u32>| matches!(d, Destination::Alone(_));
                changes += was.is_some_and(|w| on_its_own(&w) != on_its_own(&to)) as u32;
                was = Some(to);
            }
            assert!(changes <= 1, "{changes} changes at {edge:?}");
        }
    }
}

#[test]
fn pulled_out_it_stands_where_you_let_go_or_the_nearest_clear_ground() {
    let mut town = village(&[1, 2]);
    let out = town.put_down(1, [0.0, -1.6], 0, 0.3, Some(&Destination::Place(at(1, 1, 0, 1))), &usual());
    assert_eq!(out, Destination::Alone(Stand { at: [0.0, -1.6], heading: 0.3, floor: 0 }));
    let_go(&mut town, 1, out);
    assert_eq!(town.stand_of(1).unwrap().at, [0.0, -1.6]);

    let mut town = village(&[1, 2]);
    let middle = town.put_down(1, [0.0, 0.0], 0, 0.0, None, &usual());
    assert!(matches!(middle, Destination::Alone(_)), "the middle of the square is near no place");
    let_go(&mut town, 1, middle);
    assert!(HERE.distance(town.stand_of(1).unwrap().at) >= CLEAR - 1e-3);
}

#[test]
fn a_newcomer_takes_a_free_place_and_those_who_live_there_swap() {
    let mut town = village(&[1]);
    town.settle(9, Destination::Alone(alone(0.0, -3.0)));
    let right = town.put_down(9, [0.05, -1.1], 0, 0.0, None, &usual());
    assert_eq!(right, Destination::Place(at(1, 1, 0, 2)), "on the side it comes from");
    assert_eq!(town.put_down(9, [-0.05, -1.1], 0, 0.0, None, &usual()), Destination::Place(at(1, 1, 0, 0)));
    let_go(&mut town, 9, right);

    let mut full = village(&[1, 2, 0]);
    full.settle(9, Destination::Alone(alone(0.0, -3.0)));
    let next = full.put_down(9, [0.0, -1.1], 0, 0.0, None, &usual());
    assert_eq!(next, Destination::Place(at(1, 2, 0, 1)), "with no room, the building next door");
    let_go(&mut full, 9, next);

    let swap = full.put_down(1, HERE.spot(at(1, 1, 0, 2)), 0, 0.0, None, &usual());
    full.settle(1, swap);
    assert_eq!((full.address_of(1), full.address_of(2)), (Some(at(1, 1, 0, 2)), Some(at(1, 1, 0, 1))));
}

#[test]
fn two_start_a_village_from_every_direction() {
    for heading in [0.0, 1.0, 2.5, -2.0] {
        for i in 0..24 {
            let angle = i as f32 * std::f32::consts::TAU / 24.0;
            let first = Stand { at: [2.0, -1.0], heading, floor: 0 };
            let mut town = Town::default();
            town.settle(1, Destination::Alone(first));
            town.settle(2, Destination::Alone(alone(9.0, 9.0)));
            let held = [2.0 + 0.3 * angle.cos(), -1.0 + 0.3 * angle.sin()];
            let to = town.put_down(2, held, 0, 0.0, None, &usual());
            let Destination::Together { with: 1, place, .. } = to else { panic!("{to:?}") };
            assert!(town.settle(2, to));
            let side = (held[0] - first.at[0]) * heading.cos() - (held[1] - first.at[1]) * heading.sin();
            if side.abs() > 0.05 {
                assert_eq!(place, if side > 0.0 { 2 } else { 0 }, "on the side you brought it to");
            }
            let one = town.address_of(1).unwrap();
            assert!(apart(town.square_of(one).unwrap().spot(one), first.at) < 1e-4, "the first doesn't move");
            crate::village::tests::check(&town);
        }
    }
}

#[test]
fn without_room_the_two_go_to_the_nearest_clear_ground_together() {
    let mut town = Town::default();
    town.settle(1, Destination::Alone(alone(0.0, 0.0)));
    town.settle(3, Destination::Alone(alone(0.0, 1.5)));
    town.settle(2, Destination::Alone(alone(9.0, 9.0)));
    let to = town.put_down(2, [0.2, 0.0], 0, 0.0, None, &usual());
    let_go(&mut town, 2, to);
    let one = town.address_of(1).unwrap();
    let moved = apart(town.square_of(one).unwrap().spot(one), [0.0, 0.0]);
    assert!(moved > 0.1 && moved < 2.0, "{moved}");
    crate::village::tests::check(&town);
}

#[test]
fn one_brought_over_another_stands_upstairs() {
    let mut town = Town::default();
    town.settle(1, Destination::Alone(alone(0.0, 0.0)));
    town.settle(2, Destination::Alone(alone(9.0, 9.0)));
    let to = town.put_down(2, [0.02, 0.0], 1, 0.0, None, &usual());
    town.settle(2, to);
    assert_eq!((town.address_of(1), town.address_of(2)), (Some(at(1, 1, 0, 1)), Some(at(1, 1, 1, 1))));
}

#[test]
fn a_circle_is_as_large_as_its_windows_need() {
    let round = |places: &[u8], size: f32| {
        let town = village(places);
        town.grounds(1, &town.village(1).unwrap().squares, size)
    };
    let [one, two, three] = [&[1][..], &[1, 2], &[1, 2, 0]].map(|places| round(places, 1.0)[0]);
    assert!((one.radius - WIDTH / 2.0).abs() < 1e-5 && one.at == HERE.spot(at(1, 1, 0, 1)));
    assert!(one.radius < two.radius && two.radius < three.radius && three.radius < 0.7);
    for place in 0..PLACES {
        assert!(three.has(HERE.spot(at(1, 1, 0, place))));
    }
    assert!((round(&[1, 2], 2.0)[0].radius - two.radius * 2.0).abs() < 1e-5);

    let town = village(&[1, 2]);
    let small = town.model_grounds(1, [5.0, 3.0], 0.7, 1.0);
    assert!((small[0].radius - two.radius * MODEL).abs() < 1e-5 && apart(small[0].at, [5.0, 3.0]) < 1e-5, "carried it is as small as the model");

    let mut town = village(&[1]);
    town.settle(2, Destination::Place(at(1, 1, 1, 1)));
    assert_eq!(town.grounds(1, &[HERE], 1.0), [one], "upstairs takes no more ground");
    town.settle(3, Destination::Place(at(1, 3, 0, 1)));
    assert!(town.grounds(1, &[HERE], 1.0)[0].radius > 1.0, "a building across the square does");
}

/// The overlap at which a village carried along a line onto another joins it, and lets go again.
fn merges_and_splits(by: &Distances) -> [f32; 2] {
    let mut town = village(&[1, 2]);
    town.settle(9, Destination::Village { number: 2, square: Square { at: [9.0, 0.0], heading: 0.0 }, floor: 0 });
    let there = town.grounds(1, &[HERE], by.circle);
    let mut was = None;
    let mut seen: Vec<(f32, bool)> = Vec::new();
    let steps: Vec<f32> = (0..=1750).map(|i| 3.5 - i as f32 * 0.002).collect();
    for x in steps.iter().chain(steps.iter().rev()) {
        let to = town.put_down_village(2, [there[0].at[0] + x, there[0].at[1]], 0.0, was.as_ref(), by);
        let held = town.model_grounds(2, [there[0].at[0] + x, there[0].at[1]], 0.0, by.circle);
        seen.push((overlap(&held, &there), matches!(to, Ground::Village(1, _))));
        was = Some(to);
    }
    let changes: Vec<f32> = seen.windows(2).filter(|w| w[0].1 != w[1].1).map(|w| w[1].0).collect();
    changes.try_into().unwrap_or_else(|all| panic!("once each way: {all:?}"))
}

#[test]
fn a_village_merges_over_another_and_splits_further_out() {
    for by in [usual(), Distances { circle: 2.5, ..usual() }, Distances { merge: 0.5, split: 0.3, ..usual() }, Distances { split: -0.5, ..usual() }] {
        let [merges, splits] = merges_and_splits(&by);
        assert!((merges - by.merge).abs() < 0.02 && (splits - by.split).abs() < 0.02, "{by:?}: {merges} {splits}");
    }
    let mut town = village(&[1]);
    town.settle(9, Destination::Village { number: 2, square: Square { at: [9.0, 0.0], heading: 0.0 }, floor: 0 });
    assert!(town.settle_village(2, &Ground::Clear(town.turned(2, [0.6, -1.0], 0.0))), "short of that it is moved clear");
    crate::village::tests::check(&town);
}

#[test]
fn a_village_carried_onto_a_window_takes_it_in() {
    let mut town = village(&[1]);
    town.rename(1, "Work");
    town.settle(9, Destination::Alone(alone(7.0, -1.0)));
    let to = town.put_down_village(1, [7.3, -1.1], 0.0, None, &usual());
    assert!(matches!(to, Ground::Around(9, _)), "{to:?}");
    assert!(town.settle_village(1, &to));
    assert_eq!(town.village(1).unwrap().name(), "Work", "it keeps its name");
    assert!(apart(town.square_of(at(1, 1, 0, 1)).unwrap().spot(at(1, 1, 0, 1)), [7.3, -1.1]) < 1e-4, "and stands where you put it");
    assert_eq!(town.address_of(1), Some(at(1, 1, 0, 1)));
    assert_eq!(town.address_of(9).map(|a| a.building), Some(1), "beside the nearest one");
    crate::village::tests::check(&town);
}

#[test]
fn any_changes_in_any_order_keep_the_rules() {
    let mut seed = 11u32;
    let mut random = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) % n
    };
    for _ in 0..60 {
        let mut town = Town::default();
        for step in 0..60 {
            let everyone = town.everyone();
            let window = if everyone.is_empty() || random(4) == 0 { 1000 + step } else { everyone[random(everyone.len() as u32) as usize] };
            let land = [random(100) as f32 / 10.0 - 5.0, random(100) as f32 / 10.0 - 5.0];
            let heading = random(60) as f32 / 10.0;
            let number = town.villages().get(random(town.villages().len().max(1) as u32) as usize).map(|v| v.number);
            match (random(10), number) {
                (0, _) => town.close(window),
                (1, Some(number)) => {
                    let to = town.put_down_village(number, land, heading, None, &usual());
                    assert!(town.settle_village(number, &to));
                }
                (2, Some(number)) => {
                    town.rename(number, if random(2) == 0 { "Named" } else { "" });
                }
                (3, Some(number)) => {
                    town.delete(number);
                }
                (4, Some(number)) => {
                    let other = town.villages()[0].number;
                    town.join(number, other, land);
                }
                (5, Some(number)) => {
                    let near = at(number, 1 + random(6), 0, 1);
                    let to = town.next_free(near, &[0, 1]);
                    if town.exists(to) {
                        assert!(town.settle(window, Destination::Place(to)));
                    }
                }
                _ => {
                    let to = town.put_down(window, land, random(3) as u8, heading, None, &usual());
                    let_go_anywhere(&mut town, window, to);
                }
            }
            crate::village::tests::check(&town);
        }
    }
}

/// As `let_go`, but one that lives there may swap.
fn let_go_anywhere(town: &mut Town, window: u32, to: Destination<u32>) {
    match to {
        Destination::Place(_) => assert!(town.settle(window, to)),
        _ => let_go(town, window, to),
    }
}

#[test]
fn a_window_stays_behind_your_hand_without_ever_jumping() {
    // Out past the last place: it follows more slowly, but never turns back.
    let shown = |away: f32| away - stays_behind(away, f32::MAX);
    let steps: Vec<f32> = (0..=200).map(|i| i as f32 / 200.0 * LEAVES).collect();
    assert!(steps.windows(2).all(|w| shown(w[1]) > shown(w[0])));
    assert_eq!(stays_behind(LOOSE, f32::MAX), 0.0);
    assert!(stays_behind(LEAVES, f32::MAX) > 0.4 * LOOSE);
    // From one place to the next: nothing left of the pull half way, where it changes sides.
    let half = WIDTH / 2.0;
    assert!(stays_behind(half, half) == 0.0 && stays_behind(half - 0.01, half + 0.01) < 0.01);
}

#[test]
fn it_says_what_it_is_coming_near() {
    let mut town = village(&[1]);
    town.settle(9, Destination::Alone(alone(0.0, -3.0)));
    let near = |town: &Town, away: f32| town.coming_near(9, [0.0, -1.0 - away], 0, &usual());
    assert_eq!(near(&town, LEAVES + 0.01), None);
    let (to, how) = near(&town, (JOINS + LEAVES) / 2.0).unwrap();
    assert!(matches!(to, Destination::Place(a) if a.village == 1), "{to:?}");
    assert!(how > 0.0 && how < 1.0, "{how}");
    town.settle(8, Destination::Alone(alone(6.0, 0.0)));
    let (to, how) = town.coming_near(9, [6.0 + MEETS * 0.9, 0.0], 0, &usual()).unwrap();
    assert!(matches!(to, Destination::Together { with: 8, .. }) && how == 1.0, "{to:?} {how}");
}
