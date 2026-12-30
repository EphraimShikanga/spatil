use super::*;

fn monitor(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn way(from: Rectangle<i32, Logical>, to: Rectangle<i32, Logical>, orb: (f64, f64)) -> Option<[(f64, f64); 2]> {
    crossing(from, to, orb.into(), 56.0).map(|way| way.map(|at| (at.x, at.y)))
}

#[test]
fn the_orb_leaves_over_the_edge_nearest_the_other_monitor() {
    let (left, right) = (monitor(0, 0, 1920, 1080), monitor(1920, 0, 1920, 1080));
    assert_eq!(way(left, right, (100.0, 900.0)), Some([(1976.0, 900.0), (1864.0, 900.0)]));
    assert_eq!(way(right, left, (3000.0, 100.0)), Some([(1864.0, 100.0), (1976.0, 100.0)]));
    let below = monitor(200, 1080, 1280, 720);
    assert_eq!(way(left, below, (900.0, 1000.0)), Some([(900.0, 1136.0), (900.0, 1024.0)]));
    assert_eq!(way(below, left, (900.0, 1700.0)), Some([(900.0, 1024.0), (900.0, 1136.0)]));
}

#[test]
fn it_comes_in_where_the_other_monitor_is() {
    let (tall, short) = (monitor(0, 0, 1920, 1080), monitor(1920, 0, 1280, 720));
    let [out, into] = way(tall, short, (1860.0, 1020.0)).unwrap();
    assert_eq!((out, into), ((1976.0, 664.0), (1864.0, 664.0)));
}

#[test]
fn monitors_that_mirror_each_other_have_no_edge_between_them() {
    assert_eq!(way(monitor(0, 0, 1920, 1080), monitor(0, 0, 1280, 720), (10.0, 10.0)), None);
}

#[test]
fn sound_and_brightness_leave_it_open_and_going_somewhere_doesnt() {
    assert!(leaves_the_drawer_open(&Action::VolumeMute) && leaves_the_drawer_open(&Action::Screenshot(spatil_config::keybindings::Shot::View)));
    assert!(!leaves_the_drawer_open(&Action::Village(2)) && !leaves_the_drawer_open(&Action::Exec("kitty".into())));
}
