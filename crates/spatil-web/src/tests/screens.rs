use super::*;

const CROSSING: usize = 3;
const BROWSER: usize = 1;

/// How much of window `i` shows through monitor `m`, 0..1 of its width.
fn share(s: &Screens, m: usize, i: usize) -> f32 {
    let [left, _, scale] = s.project(m, i);
    let width = s.windows[i].size[0] * scale;
    ((left + width).min(MONITORS[m][2]) - left.max(0.0)).max(0.0) / width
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
fn a_window_stands_half_on_each_monitor() {
    let s = Screens::new();
    let (a, b) = (share(&s, 0, CROSSING), share(&s, 1, CROSSING));
    assert!((a - b).abs() < 0.02 && a > 0.4, "{a} {b}");
}

#[test]
fn dragging_it_across_the_gap_moves_it_from_one_monitor_to_the_other() {
    let mut s = Screens::new();
    for (from, to, m) in [(1020.0, 820.0, 0), (820.0, 1220.0, 1)] {
        s.grab(CROSSING, from, 300.0);
        s.drag(to, 280.0);
        settle(&mut s);
        let held = s.windows[CROSSING].at[1].value;
        assert!(held > 20.0, "held, it is off the floor");
        s.release();
        settle(&mut s);
        assert!(share(&s, m, CROSSING) > 0.99 && share(&s, 1 - m, CROSSING) < 0.01);
        assert!((s.windows[CROSSING].at[1].value - held).abs() < 0.1, "it stays where it was let go");
        s.grab(CROSSING, to, 280.0);
        s.drag(to, 400.0);
        s.release();
        settle(&mut s);
        assert_eq!(s.windows[CROSSING].at[1].value, 0.0);
    }
}

#[test]
fn it_cannot_be_dragged_off_the_monitors() {
    let mut s = Screens::new();
    for (x, m) in [(9000.0, 1), (-9000.0, 0)] {
        s.grab(CROSSING, 1020.0, 300.0);
        s.drag(x, -9000.0);
        s.release();
        settle(&mut s);
        assert!(share(&s, m, CROSSING) > 0.99 && s.project(m, CROSSING)[1] > -0.1);
    }
}

#[test]
fn unplugging_a_monitor_moves_its_windows_over_and_plugging_it_back_returns_them() {
    let mut s = Screens::new();
    settle(&mut s);
    let before = s.places();
    s.set_plugged(1, false);
    s.set_plugged(0, false);
    assert!(s.plugged(0), "the last monitor stays");
    settle(&mut s);
    for i in 0..4 {
        assert!(share(&s, 0, i) > 0.99, "window {i} is on the monitor that is left");
    }
    s.set_plugged(1, true);
    settle(&mut s);
    assert_eq!(s.places(), before);

    s.set_plugged(1, false);
    s.grab(BROWSER, 900.0, 300.0);
    s.drag(800.0, 300.0);
    s.release();
    s.set_plugged(1, true);
    settle(&mut s);
    assert!(share(&s, 0, BROWSER) > 0.5, "one moved by hand meanwhile stays where it was put");
}
