use super::*;
use cgmath::Rotation;

use crate::camera::lens_for;
use crate::landing::{Screen, land};
use crate::village::{PLACES, REACH};

const FOVY: f32 = 45.0;
const UNIT: f32 = 1.0 / 1000.0;
const ONE: &[[f32; 4]] = &[[0.0, 0.0, 1920.0, 1080.0]];
const BESIDE: &[[f32; 4]] = &[[0.0, 0.0, 2560.0, 1440.0], [2560.0, 200.0, 1080.0, 1920.0]];
const ABOVE: &[[f32; 4]] = &[[0.0, 0.0, 1920.0, 1080.0], [0.0, -1440.0, 2560.0, 1440.0]];
const WIDE: &[[f32; 4]] = &[[0.0, 0.0, 3440.0, 1440.0]];
const TALL: &[[f32; 4]] = &[[0.0, 0.0, 1080.0, 1920.0]];
const EVERY: [&[[f32; 4]]; 5] = [ONE, BESIDE, ABOVE, WIDE, TALL];
const SQUARE: Square = Square { at: [0.4, -0.3], heading: 0.7 };

fn worlds(monitors: &[[f32; 4]]) -> [Layout; 2] {
    let main = [monitors[0][2] * UNIT, monitors[0][3] * UNIT];
    let storey = monitors.iter().map(|m| m[3] * UNIT).fold(0.0, f32::max);
    let distance = main[1] / 2.0 / (FOVY.to_radians() / 2.0).tan();
    [Family::ground(-0.6, main[1]), Family::Open].map(|family| Layout { main, storey, distance, family })
}

fn at(building: u32, floor: u8, place: u8) -> Address {
    Address { village: 1, building, floor, place }
}

fn everywhere() -> impl Iterator<Item = Address> {
    (1..=4).flat_map(|b| (0..FLOORS).flat_map(move |f| (0..PLACES).map(move |p| at(b, f, p))))
}

/// Apart along an axis of either: true of any two flat rectangles that don't meet.
fn apart(a: &Window, b: &Window) -> bool {
    let axes = [a.right(), a.up(), a.normal(), b.right(), b.up(), b.normal()];
    let crossed = [a.right(), a.up()].into_iter().flat_map(|x| [b.right(), b.up()].map(|y| x.cross(y)));
    axes.into_iter().chain(crossed).filter(|axis| axis.magnitude() > 1e-3).any(|axis| {
        let reach = |w: &Window| (w.right().dot(axis).abs() * w.size[0] + w.up().dot(axis).abs() * w.size[1]) / 2.0;
        (a.centre - b.centre).dot(axis).abs() + 1e-4 >= reach(a) + reach(b)
    })
}

#[test]
fn windows_never_overlap_whatever_their_size() {
    for monitors in EVERY {
        for layout in worlds(monitors) {
            for size in [[0.3, 0.2], [0.8, 0.6], layout.main, [9.0, 0.5], [0.5, 9.0], [9.0, 9.0]] {
                let all: Vec<Window> =
                    everywhere().map(|a| layout.window(&layout.site(&SQUARE, a), size, UNIT)).collect();
                for (i, a) in all.iter().enumerate() {
                    assert!(all[i + 1..].iter().all(|b| apart(a, b)), "{monitors:?} {size:?} {:?}", layout.family);
                }
            }
        }
    }
}

#[test]
fn two_full_villages_side_by_side_do_not_touch() {
    let mut town = Villages::default();
    town.settle(1, Destination::Land { square: SQUARE, floor: 0, number: None });
    town.settle(2, Destination::Land { square: SQUARE, floor: 0, number: None });
    for monitors in EVERY {
        for layout in worlds(monitors) {
            let all = |n: u32| -> Vec<Window> {
                let square = town.village(n).unwrap().squares[0];
                everywhere().map(|a| layout.window(&layout.site(&square, a), layout.main, UNIT)).collect()
            };
            assert!(all(1).iter().all(|a| all(2).iter().all(|b| apart(a, b))));
        }
    }
}

#[test]
fn where_you_stand_every_window_of_the_square_faces_you_and_none_is_in_the_way() {
    for monitors in EVERY {
        for layout in worlds(monitors) {
            for stood in everywhere() {
                let site = layout.site(&SQUARE, stood);
                let eye = layout.window(&site, layout.main, UNIT).centre - ahead(site.heading) * layout.distance;
                for other in everywhere() {
                    let window = layout.window(&layout.site(&SQUARE, other), layout.main, UNIT);
                    assert!(!window.seen_from_behind(eye), "{monitors:?} from {stood:?} to {other:?}");
                }
            }
        }
    }
}

#[test]
fn a_full_size_window_is_sharp_where_you_land() {
    for monitors in [ONE, WIDE, TALL] {
        let [w, h] = [monitors[0][2], monitors[0][3]];
        let screen = Screen::new(lens_for(FOVY, monitors[0], monitors[0]), h);
        for layout in worlds(monitors) {
            for place in 0..PLACES {
                let window = layout.window(&layout.site(&SQUARE, at(1, 0, place)), [w * UNIT, h * UNIT], UNIT);
                let landing = land(&window, &[screen], 0, layout.family);
                assert!((window.drawn_scale(&landing.pose, &screen) - 1.0).abs() < 1e-3);
                assert!(((window.centre - landing.pose.position).magnitude() - layout.distance).abs() < 1e-3);
            }
        }
    }
}

#[test]
fn stacked_monitors_each_show_a_floor() {
    let monitors = [[0.0, 0.0, 1920.0, 1080.0], [0.0, -1080.0, 1920.0, 1080.0]];
    let top = Screen::new(lens_for(FOVY, monitors[0], monitors[1]), 1080.0);
    let bottom = Screen::new(lens_for(FOVY, monitors[0], monitors[0]), 1080.0);
    for layout in worlds(&monitors) {
        let on = |floor| layout.window(&layout.site(&SQUARE, at(1, floor, 1)), [1.92, 1.08], UNIT);
        let pose = land(&on(0), &[bottom, top], 0, layout.family).pose;
        let to = on(1).centre - pose.position;
        let depth = to.dot(pose.forward());
        assert!((to.y / depth - top.centre[1]).abs() < 1e-3, "upstairs fills the top monitor");
        assert!((on(1).drawn_scale(&pose, &top) - 1.0).abs() < 1e-3);
    }
}

#[test]
fn windows_stand_on_their_floor_or_float_in_the_middle_of_it() {
    let [strata, aether] = worlds(ONE);
    let small = [0.8, 0.6];
    for floor in 0..FLOORS {
        let w = strata.window(&strata.site(&SQUARE, at(1, floor, 0)), small, UNIT);
        assert!((w.centre.y - 0.3 - (-0.6 + FLOOR_GAP + floor as f32 * 1.08)).abs() < 1e-5);
        let w = aether.window(&aether.site(&SQUARE, at(1, floor, 0)), small, UNIT);
        assert!((w.centre.y - floor as f32 * 1.08).abs() < 1e-5);
    }
}

#[test]
fn next_door_is_a_quarter_turn_to_the_right() {
    let [layout, _] = worlds(ONE);
    let square = Square { at: [0.0, 0.0], heading: 0.0 };
    let first = layout.site(&square, at(1, 0, 1));
    assert!(first.foot.x.abs() < 1e-4 && first.foot.z < 0.0);
    assert!(layout.site(&square, at(1, 0, 2)).foot.x > 1.0, "place 2 is on the right");
    let second = layout.site(&square, at(2, 0, 1));
    assert!(second.foot.x > 4.0 && second.foot.z.abs() < 1e-4);
    assert!((first.heading - second.heading - FRAC_PI_2).abs() < 1e-5);
}

#[test]
fn the_line_between_floors_is_sticky() {
    for layout in worlds(ONE) {
        let line = layout.foot(1);
        assert_eq!((layout.floor_at(line - 0.01), layout.floor_at(line + 0.01)), (0, 1));
        assert_eq!((layout.floor_from(line + 0.01, 0), layout.floor_from(line - 0.01, 1)), (0, 1));
        assert_eq!((layout.floor_from(line + 0.1, 0), layout.floor_from(line - 0.1, 1)), (1, 0));
        assert_eq!(layout.floor_from(line + 1.5, 0), 2);
        assert_eq!((layout.floor_at(-50.0), layout.floor_at(50.0)), (0, 2));
    }
}

#[test]
fn a_screen_above_another_shows_upstairs() {
    let screens = |monitors: &[[f32; 4]]| -> Vec<Screen> {
        monitors.iter().map(|m| Screen::new(lens_for(FOVY, monitors[0], *m), m[3])).collect()
    };
    for monitors in [ONE, BESIDE, WIDE, TALL] {
        for layout in worlds(monitors) {
            for on in 0..monitors.len() {
                assert_eq!(layout.floors_shown(&screens(monitors), on, layout.foot(1) + 0.5), [0]);
            }
        }
    }
    for layout in worlds(ABOVE) {
        let (screens, eye) = (screens(ABOVE), |floor| layout.foot(floor) + 0.54);
        assert_eq!(layout.floors_shown(&screens, 0, eye(0)), [0, 1]);
        assert_eq!(layout.floors_shown(&screens, 1, eye(0)), [1, 0]);
        assert_eq!(layout.floors_shown(&screens, 1, eye(1)), [2, 1]);
        assert_eq!(layout.floors_shown(&screens, 1, eye(2)), [2]);
    }
}

#[test]
fn a_new_village_puts_its_first_window_where_you_look() {
    for layout in worlds(ONE) {
        let point = Vector3::new(3.0, 0.0, -7.0);
        let square = layout.square_facing(point, 1.2);
        let site = layout.site(&square, at(1, 0, 1));
        assert!((site.foot.x - 3.0).abs() < 1e-3 && (site.foot.z + 7.0).abs() < 1e-3);
        assert!((site.heading - 1.2).abs() < 1e-5);
    }
}

#[test]
fn a_window_goes_down_in_the_nearest_place_or_a_new_village() {
    let mut town = Villages::default();
    town.settle(1u32, Destination::Land { square: SQUARE, floor: 0, number: None });
    for layout in worlds(BESIDE) {
        for address in everywhere() {
            let near = layout.site(&SQUARE, address).foot + Vector3::new(0.2, 0.3, -0.2);
            assert_eq!(layout.put_down(&town, near, address.floor, 0.0), Destination::Place(address));
        }
        let away = layout.middle(&SQUARE) + Vector3::new(0.0, 0.0, (REACH + 0.1) * layout.radius());
        let Destination::Land { square, floor: 1, number: None } = layout.put_down(&town, away, 1, 0.5) else {
            panic!("empty land starts a village");
        };
        assert_eq!(square.heading, 0.5);
    }
}

#[test]
fn a_thrown_window_settles_in_a_free_place_that_way() {
    let mut town = Villages::default();
    for (window, place) in [(1u32, 1), (2, 2)] {
        let to = Destination::Place(at(1, 0, place));
        if window == 1 {
            town.settle(window, Destination::Land { square: SQUARE, floor: 0, number: None });
        } else {
            town.settle(window, to);
        }
    }
    for layout in worlds(ONE) {
        let window = layout.window(&layout.site(&SQUARE, at(1, 0, 1)), [0.8, 0.6], UNIT);
        let right = window.rotation.rotate_vector(Vector3::unit_x());
        let free = |way: Vector3<f32>| layout.nearest_free(&town, window.centre, window.size, Some(1), Some(way));
        assert_eq!(free(-right), Some(at(1, 0, 0)));
        assert_eq!(free(Vector3::unit_y()), Some(at(1, 1, 1)));
        assert_ne!(free(right), Some(at(1, 0, 2)), "that one is taken");
        assert_eq!(layout.nearest_free(&town, window.centre, window.size, Some(1), None), Some(at(1, 0, 1)));
    }
}

#[test]
fn an_address_survives_a_change_of_world_and_of_monitors() {
    let mut town = Villages::default();
    town.settle(1u32, Destination::Land { square: SQUARE, floor: 0, number: None });
    let address = town.address_of(1).unwrap();
    let place = |layout: &Layout| layout.site(&town.square_of(address).unwrap(), address);
    let [strata, aether] = worlds(ONE);
    let before = place(&strata);
    let _ = (place(&aether), place(&worlds(ABOVE)[0]));
    assert_eq!(place(&strata), before);
    assert_eq!((before.foot.x, before.foot.z), (place(&aether).foot.x, place(&aether).foot.z), "straight across");
}
