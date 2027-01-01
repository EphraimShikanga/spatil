use super::*;

fn view(zoom: f64, corner: Part) -> View {
    View { zoom, wanted: zoom, corner }
}

/// Steps of a frame each until it is there.
fn settle(view: &mut View, aim: Aim, glide: &mut bool) -> usize {
    (1..).find(|_| !view.step(aim, 16.0, glide, false)).unwrap()
}

fn near(a: Part, b: Part) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

#[test]
fn presses_go_up_and_down_the_same_steps() {
    let ups: Vec<f64> = std::iter::successors(Some(1.0), |zoom| Some(pressed(*zoom, 1.25, true))).take(12).collect();
    assert!((ups[1] - 1.25).abs() < 1e-9 && (ups[2] - 1.5625).abs() < 1e-9);
    assert_eq!(ups[10..], [8.0, 8.0], "no further than the largest");
    let down = pressed(8.0, 1.25, false);
    assert!((down - 1.25f64.powi(9)).abs() < 1e-9);
    assert!((pressed(ups[3], 1.25, false) - ups[2]).abs() < 1e-9);
    assert_eq!(pressed(1.25, 1.25, false), 1.0);
    assert_eq!(pressed(1.0, 1.25, false), 1.0);
    assert!((pressed(1.4, 1.25, true) - 1.5625).abs() < 1e-9, "a press lands on a step, wherever the wheel was");
    assert!((pressed(1.4, 1.25, false) - 1.25).abs() < 1e-9);
}

#[test]
fn a_finger_can_start_slowly_and_ends_at_one() {
    let slow = (0..20).fold(1.0, |zoom, _| turned(zoom, 1.1, 0.02));
    assert!(slow > 1.03, "{slow}");
    assert_eq!(turned(1.02, 1.25, -0.1), 1.0);
    assert_eq!(turned(7.9, 2.0, 3.0), 8.0);
}

#[test]
fn the_pointer_is_where_you_point() {
    for at in [[0.0, 0.0], [0.3, 0.8], [0.5, 0.5], [0.999, 0.999]] {
        let mut view = View { wanted: 4.0, ..View::default() };
        loop {
            let moves = view.step(Aim::With(at), 16.0, &mut false, false);
            assert!(near(view.on_glass(at), at) && near(view.through(at), at), "{view:?}");
            if !moves {
                break;
            }
        }
        assert_eq!(view.zoom, 4.0);
    }
}

#[test]
fn at_the_edge_it_moves_only_when_the_pointer_gets_there() {
    let mut view = view(2.0, [0.25, 0.25]);
    view.step(Aim::Inside([0.5, 0.6], POINTER_MARGIN), 16.0, &mut false, false);
    assert_eq!(view.corner, [0.25, 0.25]);
    view.step(Aim::Inside([0.74, 0.5], POINTER_MARGIN), 16.0, &mut false, false);
    assert!(near(view.corner, [0.29, 0.25]), "{view:?}");
    assert!((view.on_glass([0.74, 0.5])[0] - 0.9).abs() < 1e-9);
    view.step(Aim::Inside([1.0, 0.0], POINTER_MARGIN), 16.0, &mut false, false);
    assert!(near(view.corner, [0.5, 0.0]), "never past the screen: {view:?}");
}

#[test]
fn what_you_look_at_stays_while_it_grows() {
    let mut view = view(2.0, [0.25, 0.25]);
    let at = [0.4, 0.5];
    let before = view.on_glass(at);
    view.wanted = 3.0;
    settle(&mut view, Aim::Inside(at, POINTER_MARGIN), &mut false);
    assert!(near(view.on_glass(at), before), "{view:?}");
}

#[test]
fn it_glides_to_where_you_type_and_is_there_at_once_without_movement() {
    let aim = Aim::Inside([0.9, 0.9], TYPING_MARGIN);
    let mut slow = view(4.0, [0.0, 0.0]);
    let mut glide = true;
    assert!(slow.step(aim, 16.0, &mut glide, false));
    assert!(slow.corner[0] > 0.05 && slow.corner[0] < 0.4, "{slow:?}");
    let steps = settle(&mut slow, aim, &mut glide);
    assert!(steps < 45 && !glide, "{steps}");
    let mut at_once = View { wanted: 4.0, ..View::default() };
    assert!(!at_once.step(aim, 16.0, &mut true, true));
    assert!(near(at_once.corner, slow.corner) && at_once.zoom == 4.0, "{at_once:?} {slow:?}");
    let place = slow.on_glass([0.9, 0.9]);
    assert!(place.iter().all(|p| (0.0..=1.0).contains(p)), "{place:?}");
}

#[test]
fn back_at_one_it_shows_the_whole_screen() {
    let mut view = View { wanted: 1.0, ..view(5.0, [0.6, 0.1]) };
    settle(&mut view, Aim::Nothing, &mut false);
    assert_eq!((view.zoom, view.corner), (1.0, [0.0, 0.0]));
}

#[test]
fn the_zoom_is_said_shortly() {
    assert_eq!(["1", "1.25", "1.56", "8"].map(|n| format!("{n}\u{d7}")), [1.0, 1.25, 1.5625, 8.0].map(in_words));
    assert_eq!(in_words(2.5), "2.5\u{d7}");
}

#[test]
fn the_label_keeps_out_of_the_way() {
    assert!(label_low(true, 0.2, 0.3) && label_low(true, 0.2, 0.6));
    assert!(!label_low(true, 0.2, 0.9));
    assert!(!label_low(false, 0.2, 0.5), "it doesn't come back before it has to");
    assert!(label_low(false, 0.2, 0.1));
}

#[test]
fn the_label_is_larger_than_normal_from_the_first_press() {
    assert_eq!(label_px(1.25), 13.0 * 2.5);
    assert_eq!(label_px(4.0), 13.0 * 4.0);
    assert_eq!(label_px(8.0), 13.0 * 5.0);
}
