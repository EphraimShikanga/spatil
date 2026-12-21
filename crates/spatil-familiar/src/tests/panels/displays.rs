use super::*;
use crate::geom::Point;

fn familiar() -> Familiar {
    Familiar::new(&spatil_config::SpatilConfig::default())
}

fn screen(name: &str, rect: [i32; 4]) -> Screen {
    Screen { name: name.into(), label: name.into(), rect, mode: String::new(), brightness: None, scale: 1.0, familiar: false }
}

#[test]
fn the_sample_draws_the_designs_slabs() {
    let (rects, width, _) = slab_layout(&crate::sample::Demo::design().displays.screens);
    assert_eq!(rects, vec![[0.0, 4.0, 88.0, 50.0], [92.0, 0.0, 92.0, 52.0]]);
    assert_eq!(width, 184.0);
}

#[test]
fn the_tilt_lands_where_chrome_measured_it() {
    // Displays.spec.json: the arrangement plate at (64, 371); slabs #12 and #14.
    let m = group_matrix([64.0, 387.0], 184.0);
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.5);
    let built_in = css3d::bounds(&m.mul(&M4::translate(0.0, 4.0, 0.0)).corners(88.0, 50.0));
    assert!(near(built_in, [143.94, 393.94, 90.14, 44.87]), "{built_in:?}");
    let hp = css3d::bounds(&m.mul(&M4::translate(92.0, 0.0, 0.0)).corners(92.0, 52.0));
    assert!(near(hp, [238.0, 390.51, 93.9, 46.43]), "{hp:?}");
}

#[test]
fn a_dragged_screen_snaps_edge_to_edge_without_overlap() {
    let screens = vec![screen("eDP-1", [0, 0, 1920, 1200]), screen("DP-1", [1920, 0, 2560, 1440])];
    assert_eq!(snap(&screens, 1, [-2400, 100]), [-2560, 0], "to the left, tops lined up");
    assert_eq!(snap(&screens, 1, [-2400, 700]), [-2560, 700], "too far down to line up");
    assert_eq!(snap(&screens, 1, [100, 1300]), [0, 1200], "under it");
    assert_eq!(snap(&screens, 1, [400, 200]), [0, 1200], "dropped on top: the nearest free edge");
    let alone = vec![screen("eDP-1", [0, 0, 1920, 1200])];
    assert_eq!(snap(&alone, 0, [500, 500]), [0, 0]);
}

#[test]
fn a_click_chooses_and_a_drag_moves_the_sample() {
    let mut f = familiar();
    let at = |x, y| Point { x, y };
    f.displays_press(&Target::DisplaySlab(0), at(150.0, 400.0));
    assert!(f.displays_release());
    assert_eq!(f.card.displays.selected.as_deref(), Some("eDP-1"));
    assert_eq!(f.display_selected(&f.displays_shown()), 0);
    // The HP dragged far left lands left of the panel, its top on the panel's.
    f.displays_press(&Target::DisplaySlab(1), at(280.0, 400.0));
    f.displays_motion(at(120.0, 402.0));
    assert!(f.displays_release());
    let d = f.displays_shown();
    assert_eq!(d.screens[1].rect[..2], [-1920, 84]);
    assert!(f.requests.is_empty(), "the sample has no host to ask");
}

#[test]
fn the_dot_carries_familiar_and_the_rows_set_scale_and_model() {
    let mut f = familiar();
    f.card.displays.slabs = vec![[140.0, 390.0, 90.0, 45.0], [238.0, 390.0, 94.0, 46.0]];
    f.displays_press(&Target::DisplayDot, Point { x: 225.0, y: 430.0 });
    f.displays_motion(Point { x: 280.0, y: 410.0 });
    f.displays_release();
    let d = f.displays_shown();
    assert!(!d.screens[0].familiar && d.screens[1].familiar);
    f.displays_activate(Target::DisplayScale(2));
    f.displays_activate(Target::DisplayModel(2));
    let d = f.displays_shown();
    assert_eq!(d.screens[1].scale, 1.5, "the chosen screen, the HP");
    assert_eq!(d.model, OutputModel::Mirror);
}

#[test]
fn live_the_panel_asks_its_host() {
    let mut f = familiar();
    f.sources.displays = Source::Live;
    f.system.displays = crate::sample::Demo::design().displays;
    f.displays_activate(Target::DisplayScale(1));
    f.set_display_brightness(0.25);
    f.system.displays.screens[1].brightness = None;
    f.set_display_brightness(0.5);
    assert_eq!(
        f.requests,
        vec![
            Request::Display(DisplayRequest::Scale("DP-1".into(), 1.25)),
            Request::Display(DisplayRequest::Brightness("DP-1".into(), 0.25)),
        ],
        "a monitor without brightness control asks nothing"
    );
}
