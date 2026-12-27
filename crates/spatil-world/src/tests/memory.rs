use super::*;

fn at(x: f32) -> Place {
    Place { home: [x, 0.0, -1.0], yaw: 0.0, minimized: false }
}

#[test]
fn undo_returns_moves_newest_first_and_forgets_the_oldest() {
    let mut u = Undo::default();
    u.push(1, at(0.0));
    u.push(2, at(1.0));
    u.push(2, at(1.0));
    assert_eq!(u.len(), 2, "the same place twice in a row is one move");
    assert_eq!(u.pop(), Some((2, at(1.0))));
    assert_eq!(u.pop(), Some((1, at(0.0))));
    assert_eq!(u.pop(), None);
    for i in 0..Undo::LIMIT + 10 {
        u.push(i as u32, at(i as f32));
    }
    assert_eq!(u.len(), Undo::LIMIT);
}

#[test]
fn the_timeline_keeps_each_new_rest_and_finds_the_one_at_a_time() {
    let mut t = Timeline::default();
    assert!(t.at(5.0).is_none());
    assert!(t.record(100.0, vec![]));
    assert!(t.record(200.0, vec![(1, at(0.5))]));
    assert!(!t.record(300.0, vec![(1, at(0.5))]), "no change, no new frame");
    assert_eq!(t.at(50.0), Some(&vec![]), "before the first, the first");
    assert_eq!(t.at(150.0), Some(&vec![]));
    assert_eq!(t.at(200.0), Some(&vec![(1, at(0.5))]));
    assert_eq!(t.at(1e9), Some(&vec![(1, at(0.5))]));
    assert_eq!(t.span(), Some((100.0, 200.0)));
}

#[test]
fn a_place_survives_its_text_to_the_millimetre() {
    let a = vec![(3, Place { home: [0.12345, 0.0, -2.5], yaw: -12.34, minimized: true }), (7, at(1.0))];
    let text = encode(&a);
    assert_eq!(text, "3:0.123,0,-2.5,-12.3,m;7:1,0,-1,0");
    let back = decode(&text).unwrap();
    assert_eq!(back[1], a[1]);
    assert!((back[0].1.home[0] - 0.123).abs() < 1e-6 && back[0].1.minimized && back[0].0 == 3);
    assert_eq!(decode(""), Some(vec![]));
}

#[test]
fn a_place_from_a_bad_link_is_refused_whole() {
    for bad in ["x:1,2,3,4", "1:1,2,3", "1:1,2,3,4,q", "1:1,NaN,3,4", "1:1,2,3,4;junk"] {
        assert_eq!(decode(bad), None, "{bad}");
    }
}

#[test]
fn the_input_log_keeps_only_its_window() {
    let mut log = InputLog::new(30_000.0);
    log.push(0.0, 'a');
    log.push(20_000.0, 'b');
    log.push(40_000.0, 'c');
    assert_eq!(log.len(), 2, "a is more than 30 s before c");
    assert_eq!(log.since(25_000.0).map(|(_, v)| *v).collect::<String>(), "c");
    assert_eq!(log.since(0.0).count(), 2);
}
