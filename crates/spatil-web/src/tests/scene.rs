use super::*;
use cgmath::{InnerSpace, Matrix, Matrix4, SquareMatrix, Vector4};
use spatil_hud::world::memory;

const W: f32 = 1440.0;
const H: f32 = 900.0;

/// The landing page's chapter camera: CSS perspective 1500 px on a 900 px frame, horizon at 240 px.
fn chapter_pose() -> Pose {
    Pose { eye: [0.0, 0.484, 1.5], pitch: 0.0, yaw: 0.0, shift: 1.0 - 2.0 * 240.0 / 900.0, fovy: 2.0 * (450.0f32 / 1500.0).atan().to_degrees() }
}

fn spec(x: f32, z: f32, status: Status) -> PaneSpec {
    PaneSpec { title: format!("pane at {x}"), w: 0.23, h: 0.16, pos: [x, 0.0, z], pitch: 0.0, yaw: 0.0, pivot: [0.0, -0.5], status, shadow: None, reveal: None, hidden: false, chapter: 0 }
}

fn scene(specs: Vec<PaneSpec>) -> Scene {
    let mut s = Scene::new(&SpatilConfig::default(), &specs, chapter_pose());
    s.viewport = [W, H];
    s
}

fn settle(s: &mut Scene) -> usize {
    let mut frames = 0;
    while s.tick(1000.0 / 60.0) {
        frames += 1;
        assert!(frames < 2000, "never settled");
    }
    frames
}

/// Where the exported CSS matrix of pane `i` sends element px `(u, v)`.
fn css_point(s: &Scene, i: usize, u: f32, v: f32) -> [f32; 2] {
    let out = s.export();
    let m: &[f32; 16] = out[i * STRIDE..i * STRIDE + 16].try_into().unwrap();
    let m: Matrix4<f32> = *<&Matrix4<f32>>::from(m);
    let p = m * Vector4::new(u, v, 0.0, 1.0);
    [p.x / p.w, p.y / p.w]
}

fn near(a: [f32; 2], b: [f32; 2], eps: f32) -> bool {
    (a[0] - b[0]).abs() < eps && (a[1] - b[1]).abs() < eps
}

#[test]
fn the_camera_matches_the_designs_frame() {
    let s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    // A pane 230 px wide standing at z 0 in the frames spans 605..835 px, its foot on the floor at 724 px.
    assert!(near(css_point(&s, 0, 0.0, 160.0), [605.0, 724.0], 0.5), "{:?}", css_point(&s, 0, 0.0, 160.0));
    assert!(near(css_point(&s, 0, 230.0, 0.0), [835.0, 564.0], 0.5), "{:?}", css_point(&s, 0, 230.0, 0.0));
}

#[test]
fn the_css_matrix_agrees_with_the_canvas_and_can_be_inverted() {
    let mut s = scene(vec![PaneSpec { pitch: 30.0, yaw: -20.0, ..spec(0.3, -0.8, Status::Works) }]);
    s.camera_cut(Pose { pitch: 12.0, yaw: 8.0, ..chapter_pose() });
    let clip = s.view_proj() * s.model(0);
    for (q, e) in [([-0.5f32, 0.5f32], [0.0f32, 0.0f32]), ([0.5, -0.5], [230.0, 160.0]), ([0.5, 0.5], [230.0, 0.0])] {
        let c = clip * Vector4::new(q[0], q[1], 0.0, 1.0);
        let px = [(c.x / c.w + 1.0) / 2.0 * W, (1.0 - c.y / c.w) / 2.0 * H];
        assert!(near(css_point(&s, 0, e[0], e[1]), px, 0.01));
    }
    let out = s.export();
    let m: &[f32; 16] = out[..16].try_into().unwrap();
    let m: Matrix4<f32> = *<&Matrix4<f32>>::from(m);
    assert!(m.determinant().abs() > 1e-9);
    assert_eq!(m.transpose().z, Vector4::new(0.0, 0.0, 1.0, 0.0), "the z row is the identity");
}

#[test]
fn a_pane_placed_on_screen_covers_that_rectangle() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.camera_cut(Pose { eye: [0.0, 0.432, 1.5], shift: 1.0 - 2.0 * 380.0 / 900.0, ..chapter_pose() });
    s.place_on_screen(0, [120.0, 300.0, 1200.0, 440.0], 0.0);
    assert!(near(css_point(&s, 0, 0.0, 0.0), [120.0, 300.0], 0.01));
    assert!(near(css_point(&s, 0, 1200.0, 440.0), [1320.0, 740.0], 0.01));
}

#[test]
fn a_throw_glides_and_settles_where_it_lands() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    let (x0, y0) = (css_point(&s, 0, 115.0, 80.0)[0], css_point(&s, 0, 115.0, 80.0)[1]);
    s.grab(0, x0, y0, 0.0);
    for k in 1..=6 {
        s.drag(x0 + 30.0 * k as f32, y0 - 20.0 * k as f32, 16.0 * k as f64);
        s.tick(16.0);
    }
    assert!(!s.release(96.0), "a sideways throw is not a flick");
    let released = s.panes[0].pos.value();
    settle(&mut s);
    let p = &s.panes[0];
    assert!(p.pos.value().x > released.x + 0.02, "it glided on after the release");
    assert!(p.pos.value().y > released.y && released.y > 0.08, "and stays as high as it went");
    assert!(p.lift.value.abs() < 1e-3);
}

#[test]
fn a_pane_stays_at_the_height_it_is_dropped_at_below_the_top_of_the_screen() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.3, -0.7, Status::Works)]);
    s.reach = Some([12.0, 1428.0, 16.0]);
    let mut drop = |i: usize, dy: f32| {
        let [x0, y0] = css_point(&s, i, 115.0, 80.0);
        s.grab(i, x0, y0, 0.0);
        s.drag(x0, y0 + dy / 2.0, 16.0);
        s.drag(x0, y0 + dy, 32.0);
        s.release(400.0);
        settle(&mut s);
        (css_point(&s, i, 115.0, 80.0)[1] - y0, css_point(&s, i, 115.0, 0.0)[1], s.panes[i].home.y)
    };
    for i in [0, 1] {
        let (moved, ..) = drop(i, -150.0);
        assert!((moved + 150.0).abs() < 1.0, "pane {i} moved {moved}");
        let (_, top, _) = drop(i, -900.0);
        assert!((top - 16.0).abs() < 1.0, "pane {i} rests at {top}");
        assert_eq!(drop(i, 900.0).2, 0.0, "and the floor still stops it");
    }
    assert_eq!(drop(0, -12.0).2, 0.0, "just off the floor, it stands on it");
}

#[test]
fn a_flick_down_minimizes_and_a_click_brings_it_back() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    let [x0, y0] = css_point(&s, 0, 115.0, 20.0);
    s.grab(0, x0, y0, 0.0);
    for k in 1..=4 {
        s.drag(x0, y0 + 40.0 * k as f32, 12.0 * k as f64);
    }
    assert!(s.release(50.0));
    settle(&mut s);
    assert!(s.panes[0].minimized);
    assert!((s.panes[0].pos.value().z + 6.0 * SITE_SCALE).abs() < 1e-3);
    s.grab(0, x0, y0, 400.0);
    s.release(420.0);
    s.restore(0);
    settle(&mut s);
    assert!(!s.panes[0].minimized && s.panes[0].pos.value().z.abs() < 1e-3, "a click on it brings it back home");
    assert!(s.panes[0].lift.value.abs() < 1e-3);
}

#[test]
fn a_flick_reads_through_uneven_pointer_events_but_not_after_a_pause() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.6, 0.0, Status::Works)]);
    let [x0, y0] = css_point(&s, 0, 115.0, 20.0);
    s.grab(0, x0, y0, 0.0);
    for (dy, t) in [(10.0, 20.0), (20.0, 40.0), (200.0, 130.0)] {
        s.drag(x0, y0 + dy, t);
    }
    assert!(s.release(180.0), "the last two moves still make a flick");

    let [x1, y1] = css_point(&s, 1, 115.0, 20.0);
    s.grab(1, x1, y1, 0.0);
    for k in 1..=4 {
        s.drag(x1, y1 + 40.0 * k as f32, 12.0 * k as f64);
    }
    assert!(!s.release(300.0), "held still before letting go");
    assert!(!s.panes[1].minimized);
}

#[test]
fn present_fills_the_screen_dims_the_world_and_dismiss_puts_it_back() {
    let mut s = scene(vec![spec(0.4, -0.6, Status::Works), spec(-0.2, 0.0, Status::Works)]);
    s.present(0);
    let frames = settle(&mut s);
    assert!(frames <= 20, "about present_ms: {frames} frames");
    assert!((s.dim() - PRESENT_DIM).abs() < 1e-4);
    let (top, bottom) = (css_point(&s, 0, 115.0, 0.0), css_point(&s, 0, 115.0, 160.0));
    let fill = (bottom[1] - top[1]) / H;
    assert!((fill - s.look.present_fill).abs() < 0.03, "fills {fill}");
    assert!((top[0] - W / 2.0).abs() < 1.0 && ((top[1] + bottom[1]) / 2.0 - H / 2.0).abs() < 1.0, "centred");
    s.dismiss();
    settle(&mut s);
    assert_eq!(s.presented(), None);
    assert_eq!(s.dim(), 0.0);
}

#[test]
fn aether_crossfades_in_switch_ms_and_lifts_the_panes() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.set_aether(true);
    assert!(s.is_aether());
    let mut ms = 0.0;
    while s.aether() < 1.0 {
        s.tick(10.0);
        ms += 10.0;
        assert!(ms <= 510.0);
    }
    assert!(ms >= 490.0);
    assert!(s.model(0).w.y > 0.05, "lifted off the floor");
}

#[test]
fn the_reveal_reclines_the_screenshot_to_window_pitch() {
    let reveal = RevealSpec { offset: [0.15, 0.0, -0.52], recline: true, yaw: 0.0, fade: [0.0, 0.0], land: true };
    let fading = RevealSpec { fade: [0.4, 1.0], ..Default::default() };
    let mut s = scene(vec![PaneSpec { reveal: Some(reveal), ..spec(0.0, 0.0, Status::Works) }, PaneSpec { reveal: Some(fading), ..spec(1.0, -2.0, Status::Works) }]);
    assert_eq!(s.export()[STRIDE + 16], 0.0, "not yet faded in");
    assert!(!s.casts(1));
    s.set_reveal(1.0);
    settle(&mut s);
    let m = s.model(0);
    let up = (m.y.truncate() / 0.16).normalize();
    assert!((up.y - 45f32.to_radians().cos()).abs() < 1e-4 && up.z < 0.0, "leans back 45°: {up:?}");
    let foot = m * Vector4::new(0.0, -0.5, 0.0, 1.0);
    assert!((foot.x - 0.15).abs() < 1e-4 && foot.y.abs() < 1e-4 && (foot.z + 0.52).abs() < 1e-4, "it pivots on its bottom edge");
    assert!(s.export()[STRIDE + 16] > 0.4 && s.casts(1));
}

#[test]
fn a_tethered_dialog_follows_its_window() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.05, 0.0, Status::Works)]);
    s.tether(1, 0);
    s.move_pane(0, Vector3::new(0.5, 0.0, -0.3));
    s.tick(16.0);
    let lag = s.panes[1].pos.value().x;
    assert!(lag < 0.5, "it trails the window");
    settle(&mut s);
    assert!((s.panes[1].pos.value() - Vector3::new(0.55, 0.0, -0.3)).magnitude() < 1e-3);
}

#[test]
fn a_config_changes_the_look_in_site_units() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    let config = spatil_config::parse("[scene_graph]\nmode = \"aether\"\nminimize_depth = 2.0\n[scene_graph.strata]\ngrid_spacing = 0.5\n[animation]\nswitch_ms = 0\n").unwrap();
    s.apply_config(&config);
    s.tick(16.0);
    assert!(s.is_aether() && s.aether() == 1.0);
    assert!((s.look.strata.grid_spacing - 0.5 * SITE_SCALE).abs() < 1e-6);
    assert!((s.look.minimize_depth - 2.0 * SITE_SCALE).abs() < 1e-6);
    assert!(spatil_config::parse("[scene_graph\n").is_err());
}

#[test]
fn reduced_motion_arrives_at_once() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.cut = true;
    s.camera_goal(Pose { eye: [4.0, 0.484, 1.5], ..chapter_pose() });
    s.set_aether(true);
    s.present(0);
    assert!(!s.tick(16.0) || !s.tick(16.0));
    assert_eq!(s.pose().eye[0], 4.0);
    assert_eq!(s.aether(), 1.0);
}

#[test]
fn a_posed_pane_moves_and_turns_on_its_springs() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.pose_pane(0, Vector3::new(0.3, 0.0, -0.4), 25.0);
    s.tick(16.0);
    assert!(s.panes[0].turn.value > 0.0 && s.panes[0].turn.value < 25.0, "it turns over time");
    settle(&mut s);
    let (home, yaw) = s.home_of(0).unwrap();
    assert!((home - Vector3::new(0.3, 0.0, -0.4)).magnitude() < 1e-6 && (yaw - 25.0).abs() < 1e-4);
    assert!((s.placed(0).yaw - 25.0).abs() < 1e-3 && (s.panes[0].pos.value().x - 0.3).abs() < 1e-3);
}

#[test]
fn a_drift_is_slower_than_a_spring_and_a_grab_stops_it() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.6, 0.0, Status::Works)]);
    s.drift(0, 0.5, true);
    s.drift(1, 0.5, false);
    for _ in 0..30 {
        s.tick(16.0);
    }
    let (soft, quick) = (s.panes[0].pos.value().z, s.panes[1].pos.value().z);
    assert!(soft > quick + 0.1, "half a second in, the drift has gone less far: {soft} vs {quick}");
    let frames = settle(&mut s);
    assert!(frames > 60 && (s.panes[0].pos.value().z + 0.5).abs() < 1e-3 && !s.panes[0].soft);
    s.drift(0, -0.5, true);
    let [x, y] = css_point(&s, 0, 115.0, 80.0);
    s.grab(0, x, y, 0.0);
    assert!(!s.panes[0].soft, "a held pane leaves the drift");
}

#[test]
fn a_group_follows_the_pane_it_is_tethered_to_and_stays_put_when_let_go() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.4, -0.3, Status::Works)]);
    s.tether(1, 0);
    s.pose_pane(0, Vector3::new(0.2, 0.0, 0.0), 0.0);
    settle(&mut s);
    assert!((s.panes[1].pos.value() - Vector3::new(0.6, 0.0, -0.3)).magnitude() < 1e-3, "it kept its offset");
    s.untether(1);
    s.pose_pane(0, Vector3::new(-0.4, 0.0, 0.0), 0.0);
    settle(&mut s);
    assert!((s.panes[1].pos.value() - Vector3::new(0.6, 0.0, -0.3)).magnitude() < 1e-3, "let go, it stays");
    assert!((s.home_of(1).unwrap().0 - Vector3::new(0.6, 0.0, -0.3)).magnitude() < 1e-3);
}

#[test]
fn walls_bend_around_the_eye_and_flatten_back_to_where_they_stood() {
    let mut s = scene(vec![spec(-0.5, 0.0, Status::Works), spec(0.5, 0.0, Status::Works)]);
    s.bend(&[0, 1], 1.0);
    settle(&mut s);
    let eye = s.pose().eye;
    for pane in &s.panes {
        let p = pane.pos.value();
        let r = ((p.x - eye[0]).powi(2) + (p.z - eye[2]).powi(2)).sqrt();
        assert!((r - 1.5).abs() < 1e-3, "on the circle through its old distance ahead: {r}");
    }
    assert!(s.home_of(0).unwrap().1 > 0.0 && s.home_of(1).unwrap().1 < 0.0, "each turns toward the eye");
    s.bend(&[0, 1], 0.0);
    settle(&mut s);
    assert!((s.panes[0].pos.value() - Vector3::new(-0.5, 0.0, 0.0)).magnitude() < 1e-3);
    assert!(s.home_of(1).unwrap().1.abs() < 1e-4);
}

#[test]
fn the_tidy_desk_sends_a_pane_back_by_its_shared_depth_and_brings_it_home() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.tidy(0, true);
    settle(&mut s);
    assert!((s.panes[0].pos.value().z + spatil_hud::world::arrange::TIDY_DEPTH * SITE_SCALE).abs() < 1e-3);
    s.tidy(0, false);
    settle(&mut s);
    assert!(s.panes[0].pos.value().z.abs() < 1e-3);
}

fn throw_right(s: &mut Scene, i: usize, t0: f64) {
    let [x0, y0] = css_point(s, i, 115.0, 80.0);
    s.grab(i, x0, y0, t0);
    for k in 1..=4 {
        s.drag(x0 + 40.0 * k as f32, y0, t0 + 16.0 * k as f64);
    }
    s.release(t0 + 400.0);
    settle(s);
}

#[test]
fn undo_puts_a_moved_pane_back_and_a_click_is_not_a_move() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.6, 0.0, Status::Works)]);
    let [x, y] = css_point(&s, 1, 115.0, 80.0);
    s.grab(1, x, y, 0.0);
    s.release(20.0);
    assert!(!s.can_undo(), "a click moves nothing");
    throw_right(&mut s, 0, 100.0);
    assert!(s.panes[0].home.x > 0.05);
    assert_eq!(s.undo(), Some(0));
    settle(&mut s);
    assert!(s.panes[0].home.x.abs() < 1e-4 && s.panes[0].pos.value().x.abs() < 1e-3);
    assert_eq!(s.undo(), None);
}

#[test]
fn undo_takes_back_a_minimize_and_a_restore_in_turn() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.minimize(0);
    s.restore(0);
    assert_eq!(s.undo(), Some(0));
    assert!(s.panes[0].minimized, "undoing the restore minimizes it again");
    assert_eq!(s.undo(), Some(0));
    assert!(!s.panes[0].minimized);
    settle(&mut s);
    assert!(s.panes[0].pos.value().z.abs() < 1e-3);
}

#[test]
fn an_arrangement_lists_what_moved_and_applies_back_through_text() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.6, 0.0, Status::Works)]);
    assert!(s.arrangement().is_empty());
    s.move_pane(1, Vector3::new(1.0, 0.2, -0.5));
    s.minimize(0);
    let text = memory::encode(&s.arrangement());
    assert_eq!(s.arrangement().len(), 2);
    s.apply(&Vec::new());
    settle(&mut s);
    assert!(s.arrangement().is_empty(), "an empty arrangement is where the page laid them out");
    s.apply(&memory::decode(&text).unwrap());
    settle(&mut s);
    assert!(s.panes[0].minimized);
    assert!((s.panes[1].home - Vector3::new(1.0, 0.2, -0.5)).magnitude() < 1e-3);
}

#[test]
fn the_timeline_keeps_each_rest_and_showing_the_past_returns_to_now() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    assert!(s.rested(0.0));
    assert!(!s.rested(10.0), "the same rest twice is kept once");
    s.move_pane(0, Vector3::new(0.5, 0.0, 0.0));
    settle(&mut s);
    assert!(s.rested(1000.0));
    s.show_time(500.0);
    settle(&mut s);
    assert!(s.panes[0].home.x.abs() < 1e-4, "at 500 ms the pane had not moved yet");
    assert!(!s.rested(1500.0), "the past is not a new rest");
    s.end_show();
    settle(&mut s);
    assert!((s.panes[0].home.x - 0.5).abs() < 1e-4);
    assert_eq!(s.timeline_len(), 2);
}

#[test]
fn a_replay_starts_from_before_the_moves_plays_them_and_ends_where_it_began() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.6, 0.0, Status::Works)]);
    s.rested(0.0);
    throw_right(&mut s, 0, 1000.0);
    s.rested(2000.0);
    let thrown = s.panes[0].home;
    let undo = s.memory_counts().0;
    assert!(s.start_replay(5000.0));
    settle(&mut s);
    assert!(s.panes[0].home.x.abs() < 1e-4, "the replay starts from before the throw");
    let mut now = 5000.0;
    let mut peak: f32 = 0.0;
    while s.replay_step(now) {
        s.tick(16.0);
        peak = peak.max(s.panes[0].pos.value().x);
        now += 16.0;
        assert!(now < 20_000.0, "the replay never ended");
    }
    assert!(peak > 0.05, "the throw played back");
    settle(&mut s);
    assert!((s.panes[0].home - thrown).magnitude() < 1e-3, "it ends where the world stood");
    assert_eq!(s.memory_counts().0, undo, "a replay adds nothing to undo");
    assert!(!s.start_replay(60_000.0), "nothing happened in the last 30 seconds");
}

#[test]
fn the_inspector_and_bundle_describe_every_pane() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.6, 0.0, Status::Planned)]);
    s.move_pane(1, Vector3::new(1.0, 0.0, 0.0));
    let one = s.inspect(1);
    assert_eq!(one["status"], "planned");
    assert_eq!(one["moved"], true);
    assert_eq!(s.inspect(9), serde_json::Value::Null);
    let b = s.bundle();
    assert_eq!(b["panes"].as_array().unwrap().len(), 2);
    assert_eq!(b["memory"]["moved"], 1);
}

#[test]
fn a_pane_sounds_from_where_it_stands() {
    let mut s = scene(vec![spec(-0.6, 0.0, Status::Works), spec(0.6, 0.0, Status::Works), spec(0.6, -4.0, Status::Works)]);
    let [left, right, far] = [0, 1, 2].map(|i| s.voice(i).unwrap());
    assert!(left.pan < -0.2 && right.pan > 0.2, "{left:?} {right:?}");
    assert!(far.gain < right.gain, "further back is quieter");
    assert!(s.voice(3).is_none());
    s.move_pane(0, Vector3::new(1.2, 0.0, 0.0));
    settle(&mut s);
    assert!(s.voice(0).unwrap().pan > 0.2, "drag it right and its sound goes right");
}

#[test]
fn tidewater_fades_in_over_the_grid_and_out_again() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    assert!(s.tidewater_frame().is_none());
    s.set_tidewater(true);
    s.tick(100.0);
    let mid = s.world_mix();
    assert!(mid > 0.0 && mid < 1.0);
    for _ in 0..30 {
        s.tick(50.0);
    }
    assert_eq!(s.tidewater_frame().unwrap().opacity, 1.0, "a finished fade lands exactly, so the grid is no longer drawn");
    s.set_tidewater(false);
    settle(&mut s);
    assert!(s.tidewater_frame().is_none());
}

#[test]
fn the_water_keeps_moving_and_the_sky_keeps_the_hour() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.set_tidewater(true);
    for _ in 0..30 {
        s.tick(50.0);
    }
    let t = s.tidewater_frame().unwrap().time;
    assert!(s.tick(16.0), "the water keeps the page drawing");
    assert!(s.tidewater_frame().unwrap().time > t);
    s.calm = true;
    s.clock_hour = 0.0;
    settle(&mut s);
    let night = s.tidewater_frame().unwrap().sky;
    s.clock_hour = 12.0;
    s.tick(16.0);
    assert!(s.tidewater_frame().unwrap().sky.zenith[2] < night.zenith[2] * 2.0, "the sky turns, it doesn't jump");
    settle(&mut s);
    assert!(s.tidewater_frame().unwrap().sky.zenith[2] > night.zenith[2] * 3.0, "noon is brighter than midnight");
    s.hour = Some(23.0);
    settle(&mut s);
    assert!(s.tidewater_frame().unwrap().sky.moon, "a chosen hour wins over the clock");
}

#[test]
fn calm_water_lets_the_page_rest() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.set_tidewater(true);
    s.calm = true;
    settle(&mut s);
    assert!(!s.tick(16.0));
}

#[test]
fn a_thrown_pane_comes_to_rest_where_it_can_be_grabbed_again() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.3, -0.7, Status::Works)]);
    s.reach = Some([620.0, 1416.0, 16.0]);
    for (i, dx) in [(0, -60.0), (0, 90.0), (1, 120.0)] {
        let [x0, y0] = css_point(&s, i, 115.0, 80.0);
        s.grab(i, x0, y0, 0.0);
        for k in 1..=10 {
            s.drag(x0 + dx * k as f32, y0, 16.0 * k as f64);
        }
        s.release(160.0);
        settle(&mut s);
        let w = s.panes[i].size[0] * 1000.0;
        let (left, right) = (css_point(&s, i, 0.0, 80.0)[0], css_point(&s, i, w, 80.0)[0]);
        assert!(left > 619.0 && right < 1417.0, "pane {i}: {left}..{right}");
    }
    // The page narrows: what stood at its edge comes along.
    s.reach = Some([620.0, 1200.0, 16.0]);
    assert!(s.gather());
    settle(&mut s);
    assert!(css_point(&s, 0, 230.0, 80.0)[0] < 1201.0);
    assert!(!s.gather(), "what is within reach stays");
}

#[test]
fn a_framed_pane_is_not_hidden_by_the_row_in_front() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.0, -0.7, Status::Works), spec(0.0, -1.4, Status::Works)]);
    s.present_at = [1000.0 / 1440.0, 0.41];
    let opacity = |s: &Scene, i: usize| s.export()[i * STRIDE + 16];
    s.frame(1);
    settle(&mut s);
    assert!(opacity(&s, 0) < 0.01 && opacity(&s, 1) > 0.9 && opacity(&s, 2) > 0.3);
    let left = css_point(&s, 1, 0.0, 80.0)[0];
    assert!(left > 620.0, "it stands beside the card, at {left}");
    s.unframe();
    settle(&mut s);
    assert!(opacity(&s, 0) > 0.9);
}

#[test]
fn presenting_another_pane_sends_the_first_one_back_smoothly() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.4, -0.7, Status::Works)]);
    let home = css_point(&s, 0, 115.0, 80.0);
    s.present(0);
    settle(&mut s);
    let front = css_point(&s, 0, 115.0, 80.0);
    s.present(1);
    s.tick(16.0);
    assert!(near(css_point(&s, 0, 115.0, 80.0), front, 40.0), "it starts back from where it was");
    settle(&mut s);
    assert!(near(css_point(&s, 0, 115.0, 80.0), home, 0.5));
    assert_eq!(s.presented(), Some(1));
}

#[test]
fn a_reflection_hangs_below_the_water_line_upside_down() {
    let s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    let pane = css_point(&s, 0, 115.0, 20.0);
    let m = s.mirrors(&[0]);
    assert_eq!(m.len(), 17);
    let mm: &[f32; 16] = m[..16].try_into().unwrap();
    let mm: Matrix4<f32> = *<&Matrix4<f32>>::from(mm);
    let at = |v: f32| {
        let p = mm * Vector4::new(115.0, v, 0.0, 1.0);
        [p.x / p.w, p.y / p.w]
    };
    let (top, bottom) = (at(20.0), at(140.0));
    assert!(top[1] > pane[1] && top[1] > bottom[1], "the pane's top is the reflection's lowest point");
    assert!((top[0] - pane[0]).abs() < 1.0, "straight below it");
    assert_eq!(m[16], 1.0);
}

#[test]
fn a_seated_pane_stands_there_at_once_and_is_no_move_to_undo() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    s.seat(0, Vector3::new(0.2, 0.3, 0.0), 0.0, [0.4, 0.25]);
    assert_eq!(s.panes[0].pos.value(), Vector3::new(0.2, 0.3, 0.0));
    let (a, b) = (css_point(&s, 0, 0.0, 0.0), css_point(&s, 0, 400.0, 250.0));
    assert!(near([b[0] - a[0], b[1] - a[1]], [400.0, 250.0], 0.5), "{a:?} {b:?}");
    assert!(!s.can_undo() && s.arrangement().is_empty());
}

#[test]
fn aether_lift_scales_the_float_and_leaves_labels_under_the_floor() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works), spec(0.4, 0.0, Status::Works), PaneSpec { pos: [0.0, -0.08, 0.0], ..spec(0.0, 0.0, Status::Works) }]);
    s.aether_lift = 0.25;
    s.set_aether(true);
    settle(&mut s);
    for i in 0..2 {
        let y = s.placed(i).pos.y;
        assert!(y > 0.0 && y <= AETHER_LIFT * 0.25 * 1.6 + 1e-4, "pane {i} floats a quarter as high: {y}");
    }
    assert!((s.placed(2).pos.y + 0.08).abs() < 1e-4, "the label stays put");
}

#[test]
fn a_cleared_pane_fades_out_and_back() {
    let mut s = scene(vec![spec(0.0, 0.0, Status::Works)]);
    settle(&mut s);
    let whole = s.export()[16];
    s.set_cleared(0, true);
    s.tick(1000.0 / 60.0);
    assert!(s.export()[16] > whole * 0.5, "it fades rather than vanishing");
    settle(&mut s);
    assert!(s.export()[16] < 0.01, "then it has gone");
    s.set_cleared(0, false);
    settle(&mut s);
    assert!((s.export()[16] - whole).abs() < 1e-3, "and back as it was");
}

#[test]
fn fog_reach_stretches_how_far_panes_fade() {
    let mut s = scene(vec![spec(0.0, -10.0, Status::Works)]);
    settle(&mut s);
    assert_eq!(s.export()[16], 0.0, "past the landing's fog, gone");
    s.fog_reach = 4.0;
    settle(&mut s);
    assert!(s.export()[16] > 0.5, "stretched, it shows through the fog: {}", s.export()[16]);
}
