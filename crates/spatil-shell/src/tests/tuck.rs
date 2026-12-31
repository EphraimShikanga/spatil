use super::*;
use crate::geom::Point;
use crate::system::NowPlaying;
use spatil_config::SpatilConfig;

const ALL: [Corner; 4] = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];
const FAR: Point = Point { x: 900.0, y: 500.0 };

fn familiar(look: FocusedOrb) -> Familiar {
    let mut config = SpatilConfig::default();
    config.shell.focused_orb = look.as_str().into();
    let mut familiar = Familiar::new(&config);
    familiar.zone = Rect::new(0, 0, 1920, 1080);
    familiar.pointer = FAR;
    familiar.focused = true;
    familiar
}

fn run(familiar: &mut Familiar, seconds: f32) {
    for _ in 0..(seconds * 60.0) as usize {
        familiar.now_ms += 1000.0 / 60.0;
        familiar.tick_orb(1000.0 / 60.0);
    }
}

/// The rim in one piece, as it is while nobody sees or hears you.
fn whole(familiar: &Familiar) -> GapLine {
    let [Some(line), None] = familiar.rim() else { panic!("one piece") };
    line
}

fn in_corner(familiar: &Familiar, by: f64) -> Point {
    let [x, y] = familiar.corner_point().map(f64::from);
    Point::new(if x > 0.0 { x - by } else { by }, if y > 0.0 { y - by } else { by })
}

#[test]
fn the_rim_wraps_the_orbs_own_corner_and_the_orb_is_gone() {
    for corner in ALL {
        let mut f = familiar(FocusedOrb::Rim);
        f.preview_orb_corner(corner);
        run(&mut f, 2.0);
        let line = whole(&f);
        assert!((line.len - RIM_LEN).abs() < 0.5, "{corner:?}: {}", line.len);
        let [x, y] = line.round.at(line.from + line.len * 0.5);
        let [cx, cy] = f.corner_point();
        assert!((x - cx).abs() < 8.0 && (y - cy).abs() < 8.0, "{corner:?}: the middle is at {x} {y}");
        assert_eq!(f.frame.as_ref().unwrap().small[0], 0.0, "nothing of the orb is left");
        assert!(!f.orb_whole());
    }
}

#[test]
fn the_small_clock_stands_in_its_strip_in_every_corner() {
    for corner in ALL {
        let mut f = familiar(FocusedOrb::Clock);
        f.preview_orb_corner(corner);
        run(&mut f, 2.0);
        assert_eq!(f.rim(), [None, None]);
        let frame = f.frame.as_ref().unwrap();
        assert!((frame.rect[2] - CLOCK).abs() < 0.2);
        assert_eq!(frame.small[0], 1.0);
        assert!(frame.small[1] < 0.01, "only the four main marks show");
        let (width, right) = f.clock_strip().unwrap();
        let strip = if right { [1920.0 - width, 1920.0] } else { [0.0, width] };
        assert!(frame.rect[0] >= strip[0] && frame.rect[0] + frame.rect[2] <= strip[1], "{corner:?}: {:?}", frame.rect);
    }
}

#[test]
fn a_timers_line_passes_the_small_clock_without_touching_it() {
    for corner in ALL {
        for width in [2.0, 3.0, 6.0] {
            let mut f = familiar(FocusedOrb::Clock);
            f.theme.timer_line_width = width;
            f.preview_orb_corner(corner);
            f.pick_timer(crate::timer::TimerRow::Start { ms: 600_000, name: String::new() });
            run(&mut f, 2.0);
            let [x, y, side, _] = f.frame.as_ref().unwrap().rect;
            let line = f.timer_line().unwrap();
            let far = |along: usize| {
                let [px, py] = line.round.at(along as f32);
                (px - x - side * 0.5).hypot(py - y - side * 0.5) - side * 0.5 - line.width * 0.5
            };
            let nearest = (0..line.round.length() as usize).map(far).fold(f32::INFINITY, f32::min);
            assert!(nearest > 0.9, "{corner:?}, {width} wide: {nearest} between them");
        }
    }
}

#[test]
fn nothing_focused_leaves_the_orb_whole_and_no_rim() {
    let mut f = familiar(FocusedOrb::Rim);
    f.focused = false;
    run(&mut f, 1.0);
    assert!(f.rim() == [None, None] && f.orb_whole());
    assert_eq!(f.frame.as_ref().unwrap().rect, f.orb_rect().unwrap().to_f32());
}

#[test]
fn the_pointer_in_the_corner_brings_it_back_and_only_then_can_it_be_clicked() {
    for look in [FocusedOrb::Rim, FocusedOrb::Clock] {
        let mut f = familiar(look);
        run(&mut f, 2.0);
        let on_the_orb = in_corner(&f, 48.0);
        assert!(!f.orb_contains(on_the_orb) && !f.orb_press(on_the_orb), "the corner is the window's");
        f.pointer = in_corner(&f, 20.0);
        run(&mut f, 1.0);
        assert!(f.orb_contains(on_the_orb));
        // Its far side is further out than the pointer had to come in.
        f.pointer = in_corner(&f, 60.0);
        run(&mut f, 1.0);
        assert!(f.orb_whole(), "moving over the orb keeps it");
        f.pointer = FAR;
        run(&mut f, 2.0);
        assert!(!f.orb_whole());
    }
}

#[test]
fn something_held_or_a_finger_elsewhere_leaves_it_small() {
    let mut f = familiar(FocusedOrb::Rim);
    run(&mut f, 2.0);
    f.pointer = in_corner(&f, 10.0);
    for reach in [Reach::Busy, Reach::Away] {
        f.reach = reach;
        run(&mut f, 1.0);
        assert!(!f.orb_whole(), "{reach:?}");
    }
    f.reach = Reach::Free;
    run(&mut f, 1.0);
    f.reach = Reach::Busy;
    run(&mut f, 1.0);
    assert!(f.orb_whole(), "a press there doesn't send it away");
}

#[test]
fn a_pointer_on_a_panel_beside_the_corner_is_not_at_it() {
    let mut f = familiar(FocusedOrb::Rim);
    f.zone = Rect::new(0, 40, 1920, 1040);
    f.preview_orb_corner(Corner::TopRight);
    f.pointer = Point::new(1910.0, 30.0);
    run(&mut f, 1.0);
    assert!(!f.orb_whole());
    let line = whole(&f);
    let [_, y] = line.round.at(line.from + line.len * 0.5);
    assert!(y > 40.0, "and the rim is inside what the panel leaves: {y}");
}

#[test]
fn what_it_has_to_say_brings_it_back() {
    let mut banner = familiar(FocusedOrb::Rim);
    run(&mut banner, 2.0);
    banner.demo_alert();
    run(&mut banner, 1.0);
    assert!(banner.orb_whole(), "a banner");
    run(&mut banner, 8.0);
    assert!(!banner.orb_whole(), "and away again after it");

    let mut level = familiar(FocusedOrb::Clock);
    run(&mut level, 2.0);
    level.level_command("volume", &[0.5]);
    run(&mut level, 0.8);
    assert!(level.orb_whole(), "Level");
    run(&mut level, 6.0);
    assert!(!level.orb_whole());

    let mut card = familiar(FocusedOrb::Rim);
    run(&mut card, 2.0);
    card.open_orb();
    run(&mut card, 1.0);
    assert!(card.orb_whole(), "the control centre");
}

#[test]
fn music_alone_does_not_keep_it_out_but_a_media_key_does() {
    let mut f = familiar(FocusedOrb::Rim);
    f.system.now_playing = Some(NowPlaying { title: "Evening mix".into(), artist: String::new(), playing: true, progress: 0.3 });
    run(&mut f, 2.0);
    assert!(!f.orb_whole());
    f.flash_crown();
    run(&mut f, 1.0);
    assert!(f.orb_whole());
}

#[test]
fn with_animations_off_it_changes_at_once() {
    let mut f = familiar(FocusedOrb::Rim);
    f.theme.fades = true;
    f.tick_orb(16.0);
    assert_eq!(f.small(), 1.0);
    f.focused = false;
    f.tick_orb(16.0);
    assert_eq!(f.small(), 0.0);
}

#[test]
fn a_camera_in_use_shows_on_the_rim() {
    let mut f = familiar(FocusedOrb::Rim);
    run(&mut f, 2.0);
    let quiet = whole(&f).color;
    f.agent.privacy = true;
    run(&mut f, 2.0);
    let [Some(one), Some(other)] = f.rim() else { panic!("a piece on both sides of the light") };
    for piece in [one, other] {
        assert!(piece.color != quiet && (piece.color[0] - f.params.palette.amber[0]).abs() < 0.02);
    }
    assert!((one.len - other.len).abs() < 0.01 && one.from + one.len < other.from, "with room for the light between them");
}
