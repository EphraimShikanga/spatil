use super::*;

const CROSSING: usize = 3;

/// How much of pane `i` shows in `view`, 0..1 of its width.
fn share(s: &Screens, view: &View, i: usize) -> f32 {
    let [left, _, scale] = s.project(view, i);
    let width = s.panes[i].size[0] * scale;
    ((left + width).min(view.rect[2]) - left.max(0.0)).max(0.0) / width
}

fn settle(s: &mut Screens) {
    for _ in 0..2000 {
        if !s.tick(16.0) {
            return;
        }
    }
    panic!("never settled");
}

#[test]
fn a_window_stands_half_in_each_view() {
    let s = Screens::new();
    let (a, b) = (share(&s, &VIEWS[0], CROSSING), share(&s, &VIEWS[1], CROSSING));
    assert!((a - b).abs() < 0.06 && a > 0.4, "{a} {b}");
}

#[test]
fn dragging_it_across_the_gap_moves_it_from_one_monitor_to_the_other() {
    let mut s = Screens::new();
    for (from, to, view) in [(1030.0, 840.0, 0), (840.0, 1220.0, 1)] {
        s.grab(CROSSING, from, 400.0);
        s.drag(to, 380.0);
        settle(&mut s);
        assert!(s.panes[CROSSING].at[1].value > 0.0, "held, it is off the floor");
        s.release();
        settle(&mut s);
        assert!(share(&s, &VIEWS[view], CROSSING) > 0.99);
        assert!(share(&s, &VIEWS[1 - view], CROSSING) < 0.01);
        assert_eq!(s.panes[CROSSING].at[1].value, 0.0);
    }
}

#[test]
fn it_cannot_be_dragged_off_the_monitors() {
    let mut s = Screens::new();
    s.grab(CROSSING, 1030.0, 400.0);
    s.drag(9000.0, -9000.0);
    s.release();
    settle(&mut s);
    assert!(share(&s, &VIEWS[1], CROSSING) > 0.9);
}
