use super::*;
use crate::village::{Destination, Square, Villages};

const WIDE: Area = Area { x: 8, y: 40, w: 1904, h: 1032 };
const TALL: Area = Area { x: 8, y: 8, w: 1064, h: 1904 };
const GAP: i32 = 8;

fn grouped(windows: &[u32]) -> Glasses<u32> {
    let mut glasses = Glasses::default();
    glasses.tile("A", windows);
    glasses
}

fn rects(glasses: &Glasses<u32>, area: Area) -> Vec<Area> {
    glasses.get("A").unwrap().tiles(area, GAP).into_iter().map(|(_, tile)| tile).collect()
}

fn overlap(a: Area, b: Area) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// The tiles and the lines between them fill the area, with nothing twice.
fn fills(glass: &Glass<u32>, area: Area) {
    let tiles: Vec<Area> = glass.tiles(area, GAP).into_iter().map(|(_, tile)| tile).collect();
    for (i, a) in tiles.iter().enumerate() {
        assert!(a.w > 0 && a.h > 0, "{a:?}");
        assert!(a.x >= area.x && a.y >= area.y && a.x + a.w <= area.x + area.w && a.y + a.h <= area.y + area.h, "{a:?}");
        for b in &tiles[i + 1..] {
            assert!(!overlap(*a, *b), "{a:?} {b:?}");
        }
    }
    let covered: i64 = tiles.iter().map(|t| t.w as i64 * t.h as i64).sum();
    let lines: i64 = glass.lines(area, GAP).iter().map(|(_, l)| l.w as i64 * l.h as i64).sum();
    // The two lines of four cross once.
    let crossing = if tiles.len() == 4 && !area.tall() { (GAP * GAP) as i64 } else { 0 };
    assert_eq!(covered + lines - crossing, area.w as i64 * area.h as i64);
}

#[test]
fn one_to_four_fill_a_wide_monitor() {
    assert_eq!(rects(&grouped(&[1]), WIDE), [WIDE]);
    assert_eq!(rects(&grouped(&[1, 2]), WIDE), [Area::new(8, 40, 948, 1032), Area::new(964, 40, 948, 1032)]);
    let three = rects(&grouped(&[1, 2, 3]), WIDE);
    assert!(three[0].w > three[1].w && three[0].h == WIDE.h);
    assert_eq!((three[1].x, three[1].w), (three[2].x, three[2].w));
    assert_eq!(three[2].y, three[1].y + three[1].h + GAP);
    let four = rects(&grouped(&[1, 2, 3, 4]), WIDE);
    assert_eq!((four[0].y, four[0].x), (four[1].y, four[2].x));
    for n in 1..=4 {
        fills(grouped(&[1, 2, 3, 4][..n]).get("A").unwrap(), WIDE);
    }
}

#[test]
fn on_a_tall_monitor_they_are_stacked() {
    for n in 1..=4 {
        let glasses = grouped(&[1, 2, 3, 4][..n]);
        let tiles = rects(&glasses, TALL);
        assert_eq!(tiles.len(), n);
        assert!(tiles.iter().all(|t| t.x == TALL.x && t.w == TALL.w));
        assert!(tiles.windows(2).all(|t| t[0].y < t[1].y && (t[0].h - t[1].h).abs() <= GAP));
        fills(glasses.get("A").unwrap(), TALL);
    }
}

#[test]
fn dragging_a_line_gives_one_side_what_the_other_loses() {
    let mut glasses = grouped(&[1, 2]);
    let glass = glasses.get_mut("A").unwrap();
    glass.move_line(Line::Upright, (1200.0, 0.0), WIDE, GAP);
    let line = glass.lines(WIDE, GAP)[0].1;
    assert!((line.x + GAP / 2 - 1200).abs() <= 1, "{line:?}");
    fills(glass, WIDE);
    // Neither side can be closed, however far it goes.
    for to in [-9000.0, 9000.0] {
        glass.move_line(Line::Upright, (to, 0.0), WIDE, GAP);
        assert!(glass.tiles(WIDE, GAP).iter().all(|(_, t)| t.w > 200));
        fills(glass, WIDE);
    }

    let mut stacked = grouped(&[1, 2, 3, 4]);
    let glass = stacked.get_mut("A").unwrap();
    for line in 0..3 {
        for to in [-9000.0, 9000.0] {
            glass.move_line(Line::Across(line), (0.0, to), TALL, GAP);
            assert!(glass.tiles(TALL, GAP).iter().all(|(_, t)| t.h > 100));
            fills(glass, TALL);
        }
    }
    // Another window starts them even again.
    glasses.add("A", 3, Side::Right, None);
    fills(glasses.get("A").unwrap(), WIDE);
    assert_eq!(rects(&glasses, WIDE), rects(&grouped(&[1, 2, 3]), WIDE));
}

#[test]
fn a_window_outside_the_group_shows_alone_and_the_group_stays_together() {
    let mut glasses = grouped(&[1, 2]);
    glasses.focus("A", 7);
    assert_eq!(glasses.shown("A"), [7]);
    assert_eq!(glasses.get("A").unwrap().group(), [1, 2]);
    glasses.focus("A", 2);
    assert_eq!(glasses.shown("A"), [1, 2]);
    // Its own monitor, wherever it is asked for.
    glasses.focus("A", 7);
    assert_eq!(glasses.focus("B", 1), "A");
    assert_eq!((glasses.shown("A"), glasses.shown("B")), (vec![1, 2], vec![]));
}

#[test]
fn a_lone_window_goes_to_the_monitor_you_choose_unless_it_is_on_one() {
    let mut glasses = Glasses::default();
    glasses.focus("A", 1);
    assert_eq!(glasses.focus("B", 1), "A");
    glasses.step_back("A");
    assert_eq!(glasses.focus("B", 1), "B");
    assert_eq!(glasses.come_back("A"), Vec::<u32>::new());
}

#[test]
fn stepping_back_and_forward_brings_the_same_ones() {
    let mut glasses = grouped(&[1, 2, 3]);
    assert_eq!(glasses.step_back("A"), [1, 2, 3]);
    assert_eq!(glasses.shown("A"), Vec::<u32>::new());
    assert_eq!(glasses.come_back("A"), [1, 2, 3]);
    glasses.focus("A", 9);
    glasses.step_back("A");
    assert_eq!(glasses.come_back("A"), [9]);
    assert_eq!(Glasses::<u32>::default().come_back("A"), Vec::<u32>::new());
}

#[test]
fn adding_goes_to_the_side_asked_for() {
    let sides = |start: &[u32], side| {
        let mut glasses = grouped(start);
        assert_eq!(glasses.add("A", 9, side, None), None);
        glasses.shown("A")
    };
    assert_eq!(sides(&[1], Side::Left), [9, 1]);
    assert_eq!(sides(&[1], Side::Right), [1, 9]);
    assert_eq!(sides(&[1, 2], Side::Left), [9, 1, 2]);
    assert_eq!(sides(&[1, 2], Side::Right), [1, 2, 9]);
    // Under the large one, which stays where it is.
    assert_eq!(sides(&[1, 2, 3], Side::Left), [1, 2, 9, 3]);
    assert_eq!(sides(&[1, 2, 3], Side::Right), [1, 2, 3, 9]);
    assert_eq!(sides(&[], Side::Left), [9]);
}

#[test]
fn adding_joins_what_was_there_last() {
    let mut glasses = grouped(&[1, 2]);
    glasses.step_back("A");
    glasses.add("A", 3, Side::Right, None);
    assert_eq!(glasses.shown("A"), [1, 2, 3]);
    // Seen alone last, so it is what the new one goes beside.
    glasses.focus("A", 8);
    glasses.add("A", 9, Side::Left, None);
    assert_eq!(glasses.shown("A"), [9, 8]);
    // One of them put at the other side only changes places.
    glasses.add("A", 9, Side::Right, None);
    assert_eq!(glasses.shown("A"), [8, 9]);
}

#[test]
fn a_fifth_takes_the_tile_of_the_one_you_type_in() {
    let mut glasses = grouped(&[1, 2, 3, 4]);
    assert_eq!(glasses.add("A", 5, Side::Left, Some(2)), Some(2));
    assert_eq!(glasses.shown("A"), [1, 5, 3, 4]);
    assert_eq!(glasses.add("A", 6, Side::Left, Some(77)), Some(4));
    assert_eq!(glasses.shown("A"), [1, 5, 3, 6]);
}

#[test]
fn a_window_is_on_one_monitor_at_most() {
    let mut glasses = grouped(&[1, 2, 3]);
    glasses.add("B", 2, Side::Left, None);
    assert_eq!((glasses.shown("A"), glasses.shown("B")), (vec![1, 3], vec![2]));
    glasses.tile("B", &[1, 2]);
    assert_eq!((glasses.shown("A"), glasses.shown("B")), (vec![3], vec![1, 2]));
    assert_eq!((glasses.monitor_of(3), glasses.monitor_of(1), glasses.monitor_of(9)), (Some("A"), Some("B"), None));
}

#[test]
fn an_apps_own_button_shows_it_alone_and_again_the_group() {
    let mut glasses = grouped(&[1, 2, 3]);
    glasses.show_alone("A", 2);
    assert_eq!(glasses.shown("A"), [2]);
    assert!(glasses.show_group(2));
    assert_eq!(glasses.shown("A"), [1, 2, 3]);
    glasses.focus("A", 9);
    assert!(!glasses.show_group(9));
    assert_eq!(glasses.shown("A"), [9]);
}

#[test]
fn sending_one_back_leaves_the_others() {
    let mut glasses = grouped(&[1, 2, 3]);
    glasses.send_back(2);
    assert_eq!(glasses.shown("A"), [1, 3]);
    glasses.send_back(1);
    assert_eq!(glasses.shown("A"), [3]);
    // The last one is still what comes forward.
    glasses.send_back(3);
    assert_eq!(glasses.shown("A"), Vec::<u32>::new());
    assert_eq!(glasses.come_back("A"), [3]);
    // Unless a group is behind it.
    glasses.tile("A", &[1, 2]);
    glasses.focus("A", 9);
    glasses.send_back(9);
    assert_eq!(glasses.shown("A"), [1, 2]);
}

#[test]
fn a_closed_window_is_never_brought_back() {
    let mut glasses = grouped(&[1, 2]);
    glasses.forget(1);
    assert_eq!(glasses.shown("A"), [2]);
    glasses.forget(2);
    assert_eq!(glasses.come_back("A"), Vec::<u32>::new());
    // One of a group shown alone: the others are behind it.
    glasses.tile("A", &[1, 2, 3]);
    glasses.show_alone("A", 1);
    glasses.forget(1);
    assert_eq!(glasses.shown("A"), [2, 3]);
    // Closed while it stood in its place, it brings nothing out.
    glasses.focus("A", 9);
    glasses.step_back("A");
    glasses.forget(9);
    assert_eq!(glasses.shown("A"), Vec::<u32>::new());
}

#[test]
fn a_monitor_that_goes_takes_its_group_with_it() {
    let mut glasses = grouped(&[1, 2]);
    assert_eq!(glasses.remove_monitor("A"), [1, 2]);
    assert_eq!(glasses.monitor_of(1), None);
    assert_eq!(glasses.remove_monitor("A"), Vec::<u32>::new());
}

#[test]
fn a_floor_is_tiled_as_it_stands() {
    assert_eq!(floor_order::<u32>(&[], None, false), Vec::<u32>::new());
    assert_eq!(floor_order(&[1], Some(1), false), [1]);
    assert_eq!(floor_order(&[1, 2], Some(2), false), [1, 2]);
    // The large tile is on the left.
    assert_eq!(floor_order(&[1, 2, 3], Some(2), false), [2, 1, 3]);
    assert_eq!(floor_order(&[1, 2, 3], None, false), [1, 2, 3]);
    assert_eq!(floor_order(&[1, 2, 3], Some(9), false), [1, 2, 3]);
    assert_eq!(floor_order(&[1, 2, 3], Some(3), true), [1, 2, 3]);
}

#[test]
fn tiling_a_floor_replaces_the_group_there() {
    for floor in [&[1u32, 2, 3][..0], &[1], &[1, 2], &[1, 2, 3]] {
        let mut glasses = grouped(&[8, 9]);
        let shown = if floor.is_empty() { &[8, 9] } else { floor };
        glasses.tile("A", floor);
        assert_eq!(glasses.shown("A"), shown);
        let mut empty = Glasses::default();
        empty.tile("A", floor);
        assert_eq!(empty.shown("A"), floor);
    }
    let mut glasses = grouped(&[8, 9]);
    glasses.tile("A", &[1, 8]);
    glasses.step_back("A");
    assert_eq!(glasses.come_back("A"), [1, 8]);
}

#[test]
fn a_group_from_two_workspaces_leaves_every_address_alone() {
    let mut villages = Villages::default();
    let on = |x| Destination::Village { number: x as u32 / 100 + 1, square: Square::facing([x, 0.0], 0.0), floor: 0 };
    villages.settle(1, on(0.0));
    villages.settle(2, on(100.0));
    assert_ne!(villages.address_of(1).unwrap().village, villages.address_of(2).unwrap().village);
    let before = [villages.address_of(1), villages.address_of(2)];
    let mut glasses = Glasses::default();
    glasses.focus("A", 1);
    glasses.add("A", 2, Side::Right, None);
    assert_eq!(glasses.shown("A"), [1, 2]);
    glasses.step_back("A");
    assert_eq!([villages.address_of(1), villages.address_of(2)], before);
}
