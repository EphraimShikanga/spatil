use super::*;
use cgmath::{Deg, InnerSpace, Rotation3};

const DT: f32 = 1.0 / 60.0;
const LENGTH: f32 = 0.25;

fn tile(size: [f32; 2]) -> Drawn {
    Drawn { centre: Vector3::new(0.0, 0.0, -2.0), rotation: Quaternion::from_angle_y(Deg(0.0)), size, opacity: 1.0 }
}

fn frames(growth: &mut Growth, end: &Drawn) -> Vec<Drawn> {
    let mut frames = vec![growth.at(end)];
    while growth.grows() {
        growth.tick(DT);
        frames.push(growth.at(end));
    }
    frames
}

#[test]
fn over_the_glass_it_grows_from_a_little_smaller_and_beside() {
    let end = tile([2.0, 1.0]);
    let frames = frames(&mut Growth::over([5.0, 0.0], LENGTH), &end);
    let (first, last) = (frames[0], frames[frames.len() - 1]);
    assert_eq!((first.size, first.opacity), ([1.8, 0.9], 0.0));
    assert!((first.centre.x - 0.08).abs() < 1e-5 && first.centre.y == 0.0);
    assert_eq!((last.size, last.opacity), (end.size, 1.0));
    assert!((last.centre - end.centre).magnitude() < 1e-6);
    for pair in frames.windows(2) {
        assert!(pair[1].size[0] >= pair[0].size[0] && pair[1].size[1] >= pair[0].size[1], "it only grows");
        assert!(pair[1].centre.x <= pair[0].centre.x, "and only comes nearer");
        assert!(pair[1].opacity >= pair[0].opacity);
    }
}

#[test]
fn from_right_behind_the_glass_it_grows_in_the_middle() {
    let first = Growth::over([0.0, 0.0], LENGTH).at(&tile([2.0, 1.0]));
    assert_eq!(first.centre, tile([2.0, 1.0]).centre);
}

#[test]
fn an_app_that_changes_its_size_meanwhile_never_jumps() {
    let mut growth = Growth::over([1.0, 1.0], LENGTH);
    let mut end = tile([0.8, 0.6]);
    let mut last = growth.at(&end).size;
    for frame in 0..60 {
        if frame == 6 {
            end.size = [2.0, 1.0];
        }
        if frame == 30 {
            end.size = [2.0, 1.1];
        }
        growth.tick(DT);
        let now = growth.at(&end).size;
        assert!(now[0] >= last[0] - 1e-6 && now[1] >= last[1] - 1e-6, "frame {frame}: {last:?} then {now:?}");
        assert!(now[0] - last[0] < 0.5, "frame {frame}: {last:?} then {now:?}");
        last = now;
    }
    assert_eq!(last, end.size);
    assert!(!growth.grows());
}

#[test]
fn out_of_its_place_it_comes_all_the_way() {
    let place = Drawn { centre: Vector3::new(6.0, 0.0, -9.0), rotation: Quaternion::from_angle_y(Deg(-90.0)), size: [2.0, 1.0], opacity: 1.0 };
    let end = tile([2.0, 1.0]);
    let frames = frames(&mut Growth::out_of(place, 0.42), &end);
    assert_eq!(frames[0].centre, place.centre);
    assert_eq!(frames[0].size, [1.8, 0.9]);
    let far = |at: &Drawn| (at.centre - end.centre).magnitude();
    assert!(frames.windows(2).all(|pair| far(&pair[1]) <= far(&pair[0]) + 1e-5));
    assert!(far(&frames[frames.len() - 1]) < 1e-5);
}

#[test]
fn with_less_motion_it_only_appears() {
    let mut end = tile([2.0, 1.0]);
    let mut growth = Growth::in_place(LENGTH);
    for frame in frames(&mut growth, &end) {
        assert_eq!((frame.size, frame.centre), (end.size, end.centre));
    }
    end.size = [2.0, 1.5];
    assert_eq!(growth.at(&end).size, end.size);
}

#[test]
fn it_is_forgotten_once_the_app_has_had_time_to_find_its_size() {
    let mut growth = Growth::over([0.0, 0.0], LENGTH);
    growth.at(&tile([1.0, 1.0]));
    growth.tick(1.0);
    assert!(!growth.grows() && !growth.over_and_done());
    growth.tick(1.0);
    assert!(growth.over_and_done());
}

#[test]
fn what_is_carried_looks_the_same_from_the_other_place() {
    let from = Pose::new(Vector3::new(1.0, 0.5, 2.0), 0.4, 0.1);
    let to = Pose::new(Vector3::new(-7.0, 1.5, 3.0), -1.9, -0.2);
    let drawn = Drawn { centre: from.position + from.forward() * 3.0, rotation: from.rotation(), size: [1.0, 1.0], opacity: 0.5 };
    let carried = drawn.carried(&from, &to);
    assert!((carried.centre - (to.position + to.forward() * 3.0)).magnitude() < 1e-4);
    assert!(carried.rotation.dot(to.rotation()).abs() > 1.0 - 1e-5);
    let back = carried.carried(&to, &from);
    assert!((back.centre - drawn.centre).magnitude() < 1e-4);
}

#[test]
fn out_of_an_icon_it_grows_to_the_whole_tile() {
    let end = tile([2.0, 1.0]);
    let frames = frames(&mut Growth::out_of_spot([-0.5, 0.25], [0.05, 0.05], LENGTH), &end);
    assert_eq!((frames[0].size, frames[0].centre), ([0.05, 0.05], end.centre + Vector3::new(-0.5, 0.25, 0.0)));
    assert!(frames.windows(2).all(|pair| pair[1].size[0] >= pair[0].size[0] && pair[1].size[1] >= pair[0].size[1]));
    assert_eq!(frames[frames.len() - 1].size, end.size);
}

#[test]
fn what_takes_over_goes_on_at_the_same_pace_and_appears_in_it() {
    let end = tile([2.0, 1.0]);
    let mut panel = Growth::out_of_spot([0.0, 0.0], [0.05, 0.05], LENGTH);
    (0..9).for_each(|_| panel.tick(DT));
    let before = panel.at(&end);
    let mut window = panel.handed_on(0.12);
    let first = window.at(&end);
    assert_eq!((first.size, first.centre, first.opacity), (before.size, before.centre, 0.0));
    while window.grows() {
        panel.tick(DT);
        window.tick(DT);
        assert_eq!(window.at(&end).size, panel.at(&end).size);
    }
    assert_eq!(window.at(&end).opacity, 1.0);
}

#[test]
fn a_slow_window_only_appears_in_the_panel_that_waited_for_it() {
    let end = tile([2.0, 1.0]);
    let mut panel = Growth::over([1.0, 0.0], LENGTH);
    panel.at(&end);
    panel.tick(12.0);
    let mut window = panel.handed_on(0.12);
    let first = window.at(&end);
    assert_eq!((first.size, first.opacity), (end.size, 0.0));
    assert!(window.grows() && !window.over_and_done());
    window.tick(0.121);
    assert_eq!(window.at(&end).opacity, 1.0);
    assert!(!window.over_and_done(), "its app may still find its size");
}
