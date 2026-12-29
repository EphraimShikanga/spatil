use super::*;

use crate::body::Family;
use crate::camera::lens_for;
use crate::layout::Layout;
use crate::scenery::stars;
use crate::village::{Address, Destination, PLACES, Square, Villages};

const FOVY: f32 = 45.0;
const UNIT: f32 = 1.0 / 1000.0;
const ONE: &[[f32; 4]] = &[[0.0, 0.0, 1920.0, 1080.0]];
const BESIDE: &[[f32; 4]] = &[[0.0, 0.0, 2560.0, 1440.0], [2560.0, 200.0, 1080.0, 1920.0]];
const ABOVE: &[[f32; 4]] = &[[0.0, 0.0, 1920.0, 1080.0], [0.0, -1440.0, 2560.0, 1440.0]];
const WIDE: &[[f32; 4]] = &[[0.0, 0.0, 3440.0, 1440.0]];
const TALL: &[[f32; 4]] = &[[0.0, 0.0, 1080.0, 1920.0]];
const EVERY: [&[[f32; 4]]; 5] = [ONE, BESIDE, ABOVE, WIDE, TALL];

struct Town {
    layout: Layout,
    villages: Villages<u32>,
    screens: Vec<Screen>,
}

/// Every window as large as the main monitor.
fn towns(monitors: &[[f32; 4]], windows: &[(u32, u32, u8, u8)], apart: f32) -> [Town; 2] {
    let main = [monitors[0][2] * UNIT, monitors[0][3] * UNIT];
    let storey = monitors.iter().map(|m| m[3] * UNIT).fold(0.0, f32::max);
    let distance = main[1] / 2.0 / (FOVY.to_radians() / 2.0).tan();
    let mut villages = Villages::default();
    for (id, &(village, building, floor, place)) in windows.iter().enumerate() {
        if villages.village(village).is_none() {
            let square = Square { at: [apart * (village - 1) as f32, 0.0], heading: 0.0 };
            villages.settle(id as u32, Destination::Village { square, floor: 0, number: village });
        }
        assert!(villages.settle(id as u32, Destination::Place(Address { village, building, floor, place })));
    }
    let screens = monitors.iter().map(|m| Screen::new(lens_for(FOVY, monitors[0], *m), m[3])).collect::<Vec<_>>();
    [Family::ground(-0.6, main[1]), Family::Open].map(|family| Town {
        layout: Layout { main, storey, distance, family },
        villages: villages.clone(),
        screens: screens.clone(),
    })
}

impl Town {
    fn window(&self, id: u32) -> Window {
        self.layout.window(&self.layout.home(&self.villages, id).unwrap(), self.layout.main, UNIT)
    }

    /// As if `last` were the window you last used there.
    fn sight(&self, village: u32, last: u32) -> Sight {
        let mut ids = self.villages.in_village(village);
        ids.sort_by_key(|id| *id != last);
        let front = Address { floor: 0, place: PLACES / 2, ..self.villages.address_of(last).unwrap() };
        Sight {
            windows: ids.into_iter().map(|id| self.window(id)).collect(),
            marks: stars(&self.layout, &self.villages, village),
            heading: self.layout.site(&self.villages.square_of(front).unwrap(), front).heading,
        }
    }

    fn but(&self, village: u32) -> Vec<Window> {
        let elsewhere = |id: &u32| self.villages.address_of(*id).unwrap().village != village;
        self.villages.everyone().into_iter().filter(elsewhere).map(|id| self.window(id)).collect()
    }
}

fn round_a_square(floors: u8) -> Vec<(u32, u32, u8, u8)> {
    (1..=4).flat_map(|b| (0..floors).flat_map(move |f| (0..PLACES).map(move |p| (1, b, f, p)))).collect()
}

fn one_floor(count: u8) -> Vec<(u32, u32, u8, u8)> {
    [1, 2, 0][..count as usize].iter().map(|p| (1, 1, 0, *p)).collect()
}

#[test]
fn all_of_a_workspace_shows_from_every_building_on_every_screen() {
    let sizes = [one_floor(1), one_floor(2), one_floor(3), round_a_square(1)[..9].to_vec(), round_a_square(1), round_a_square(3)];
    for (monitors, windows) in EVERY.iter().flat_map(|m| sizes.iter().map(move |w| (*m, w))) {
        for town in towns(monitors, windows, 9.0) {
            for (last, screen) in (0..windows.len() as u32).flat_map(|last| town.screens.iter().map(move |s| (last, s))) {
                let sight = town.sight(1, last);
                let pose = look_over(&sight, None, &[], None, screen).unwrap();
                let what = format!("{} windows, last {last}, {:?}, {screen:?}", windows.len(), town.layout.family);
                assert!(sight.shows_whole(&pose, &[], screen), "{what}: {pose:?}");
                assert!(sight.share(&pose, screen) >= FILLS - 1e-3, "{what}: {}", sight.share(&pose, screen));
                assert!(sight.windows.iter().all(|w| w.distance(pose.position) >= ROOM), "{what}: room round the eye");
                assert!(sight.windows.iter().all(|w| w.drawn_scale(&pose, screen) <= 1.0 + 1e-3), "{what}: none larger than it is");
            }
        }
    }
}

#[test]
fn you_look_down_at_the_front_of_the_building_you_used_last() {
    for town in towns(ONE, &round_a_square(1), 9.0) {
        for last in [1, 4, 7, 10] {
            let sight = town.sight(1, last);
            let pose = look_over(&sight, None, &[], None, &town.screens[0]).unwrap();
            assert!((pose.pitch.to_degrees() + LOOKS_DOWN[0]).abs() < 1e-3);
            let front = town.window(last).normal();
            let level = Vector3::new(pose.forward().x, 0.0, pose.forward().z).normalize();
            assert!(level.dot(front) < -0.999, "straight at it: {level:?} {front:?}");
        }
    }
}

#[test]
fn a_tall_building_before_the_one_you_used_makes_you_look_down_more() {
    let windows = round_a_square(3);
    let [town, _] = towns(ONE, &windows, 9.0);
    let sight = town.sight(1, 1);
    let pose = look_over(&sight, None, &[], None, &town.screens[0]).unwrap();
    let shallow = sight.from(LOOKS_DOWN[0], None, None, &town.screens[0]).unwrap();
    assert!(sight.hidden(&pose, &[]) <= sight.hidden(&shallow, &[]));
    assert!(!sight.windows.iter().any(|w| hides(w, &sight.windows[0], pose.position)));
}

#[test]
fn small_windows_are_never_drawn_larger_than_they_are() {
    let [town, _] = towns(ONE, &one_floor(1), 9.0);
    let mut sight = town.sight(1, 0);
    sight.windows[0].size = [0.4, 0.3];
    let pose = look_over(&sight, None, &[], None, &town.screens[0]).unwrap();
    assert!((sight.windows[0].drawn_scale(&pose, &town.screens[0]) - 1.0).abs() < 1e-3);
    assert!(sight.shows_whole(&pose, &[], &town.screens[0]), "and that counts as large enough");
}

#[test]
fn the_one_you_are_in_shows_too_if_there_is_room() {
    let mut windows = round_a_square(1);
    windows.extend(round_a_square(1).into_iter().map(|(_, building, floor, place)| (2, building, floor, place)));
    for (apart, both) in [(3.0, true), (30.0, false)] {
        for town in towns(ONE, &windows, apart) {
            let (sight, here) = (town.sight(2, 13), town.sight(1, 1));
            let screen = &town.screens[0];
            let pose = look_over(&sight, Some(&here), &town.but(2), None, screen).unwrap();
            assert!(sight.shows_whole(&pose, &town.but(2), screen));
            assert!(sight.share(&pose, screen) >= FILLS - 1e-3);
            let seen = here.points().all(|p| on_screen(p, &pose, screen).iter().all(|at| at.abs() <= 1.0));
            assert_eq!(seen, both, "{apart} apart: {pose:?}");
            assert_eq!(here.shows_whole(&pose, &town.but(1), screen), both, "so choosing it wouldn't move you");
        }
    }
}

#[test]
fn you_glide_at_the_same_height_unless_that_is_too_high_or_too_low() {
    let mut windows = round_a_square(1);
    windows.extend([(2, 1, 0, 0), (2, 1, 0, 1), (2, 1, 0, 2), (3, 1, 0, 1)]);
    for town in towns(ONE, &windows, 9.0) {
        let screen = &town.screens[0];
        let sights = [town.sight(1, 1), town.sight(2, 13), town.sight(3, 15)];
        let own: Vec<f32> = sights.iter().map(|s| look_over(s, None, &[], None, screen).unwrap().position.y).collect();
        let rise = |i: usize, height: f32| look_over(&sights[i], None, &[], Some(height), screen).unwrap();
        let a_little_higher = own[1] + 0.3;
        let pose = rise(1, a_little_higher);
        assert!((pose.position.y - a_little_higher).abs() < 1e-3, "{} {a_little_higher}", pose.position.y);
        assert!((rise(0, own[1]).position.y - own[0]).abs() < 1e-3, "a larger one needs you higher");
        let small = rise(2, 40.0);
        assert!(small.position.y < 40.0 && sights[2].share(&small, screen) >= FILLS - 1e-3, "a small one lower");
        assert!(small.position.y > own[2], "but no lower than it takes");
    }
}

#[test]
fn it_shows_whole_only_from_the_front_near_enough_and_in_the_open() {
    let [town, _] = towns(ONE, &one_floor(3), 9.0);
    let (sight, screen) = (town.sight(1, 0), &town.screens[0]);
    let pose = look_over(&sight, None, &[], None, screen).unwrap();
    assert!(sight.shows_whole(&pose, &[], screen));
    let nearer = Pose { position: pose.position + pose.forward() * 0.8, ..pose };
    assert!(!sight.shows_whole(&nearer, &[], screen), "cut off");
    let far = Pose { position: pose.position - pose.forward() * 30.0, ..pose };
    assert!(!sight.shows_whole(&far, &[], screen), "too small");
    let behind = Sight { heading: sight.heading + std::f32::consts::PI, ..sight.clone() };
    let round = look_over(&behind, None, &[], None, screen).unwrap();
    assert!(!sight.shows_whole(&round, &[], screen), "from the back");
    let halfway = pose.position + (sight.windows[0].centre - pose.position) / 2.0;
    let wall = Window { centre: halfway, rotation: pose.rotation(), size: [1.0, 1.0], pixel: UNIT };
    assert!(!sight.shows_whole(&pose, &[wall], screen), "something before it");
}

#[test]
fn an_empty_one_has_nothing_to_look_at() {
    let nothing = Sight { windows: Vec::new(), marks: Vec::new(), heading: 0.0 };
    let screen = Screen::new(lens_for(FOVY, ONE[0], ONE[0]), 1080.0);
    assert!(look_over(&nothing, None, &[], None, &screen).is_none());
}
