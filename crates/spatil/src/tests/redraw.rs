use super::*;

#[test]
fn a_frame_on_its_way_is_never_drawn_over() {
    let mut paint = Paint::Flying { again: false };
    paint.want();
    assert_eq!(paint, Paint::Flying { again: true });
    paint.want();
    assert_eq!(paint, Paint::Flying { again: true }, "it is noted once");
    paint.land();
    assert_eq!(paint, Paint::Wanted);
}

#[test]
fn a_screen_rests_once_its_last_frame_is_there() {
    let mut paint = Paint::Flying { again: false };
    paint.land();
    assert_eq!(paint, Paint::Resting);
    paint.land();
    assert_eq!(paint, Paint::Resting, "a stray vblank changes nothing");
}

#[test]
fn a_wanted_frame_is_not_lost_to_a_stray_vblank() {
    let mut paint = Paint::Resting;
    paint.want();
    paint.land();
    assert_eq!(paint, Paint::Wanted);
    assert!(paint.due());
}

#[test]
fn the_first_reason_is_the_one_that_is_told() {
    let mut painting = Painting::default();
    painting.want("a key");
    painting.want("a window");
    painting.begin(Instant::now());
    let report = painting.report();
    assert_eq!(report["last_frame_for"], "a key");
    assert_eq!(report["frames_last_second"], 1);
    assert_eq!(report["resting"], false);
    painting.want("the volume");
    painting.paint.land();
    painting.begin(Instant::now());
    assert_eq!(painting.report()["last_frame_for"], "the volume");
}

#[test]
fn the_sooner_moment_wins() {
    let now = Instant::now();
    let late = now + Duration::from_secs(5);
    assert_eq!(sooner(Some((late, "a")), Some((now, "b"))), Some((now, "b")));
    assert_eq!(sooner(None, Some((late, "a"))), Some((late, "a")));
    assert_eq!(sooner(None, None), None);
}

#[test]
fn a_frame_only_for_a_picture_is_no_news() {
    let mut painting = Painting::default();
    painting.want(PICTURE_AGAIN);
    painting.begin(Instant::now());
    assert!(!painting.news(), "or a capture of a still screen would never end");
    painting.paint.land();
    painting.want(PICTURE);
    painting.want("a key");
    painting.begin(Instant::now());
    assert!(painting.news(), "whatever else it was for counts");
}

#[test]
fn a_pointer_touches_the_screens_it_is_partly_on() {
    let screen = Rectangle::new((1920, 0).into(), (1920, 1080).into());
    let at = |x: f32, y: f32| [[x, y], [x + 24.0, y], [x + 24.0, y + 24.0], [x, y + 24.0]];
    assert!(touches(&screen, &at(2000.0, 500.0)));
    assert!(touches(&screen, &at(1900.0, 500.0)), "its right half is");
    assert!(!touches(&screen, &at(1896.0, 500.0)), "it only meets the edge");
    assert!(!touches(&screen, &at(2000.0, 1080.0)));
}
