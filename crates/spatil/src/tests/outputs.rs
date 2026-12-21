use super::*;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn at(x: f64, y: f64) -> Point<f64, Logical> {
    (x, y).into()
}

#[test]
fn one_output_holds_its_own_pixels() {
    let rects = [rect(0, 0, 1280, 800)];
    assert_eq!(index_at(&rects, at(0.0, 0.0)), Some(0));
    assert_eq!(index_at(&rects, at(1279.9, 799.9)), Some(0));
    assert_eq!(index_at(&rects, at(1280.0, 10.0)), None);
    assert_eq!(index_at(&rects, at(-0.1, 10.0)), None);
}

#[test]
fn side_by_side_outputs_split_at_the_seam() {
    let rects = [rect(0, 0, 1280, 800), rect(1280, 0, 1920, 1080)];
    assert_eq!(index_at(&rects, at(1279.0, 100.0)), Some(0));
    assert_eq!(index_at(&rects, at(1280.0, 100.0)), Some(1));
    assert_eq!(index_at(&rects, at(1300.0, 1000.0)), Some(1));
    // Below the shorter output is on neither.
    assert_eq!(index_at(&rects, at(100.0, 900.0)), None);
}

#[test]
fn clamp_keeps_a_point_inside() {
    let rects = [rect(0, 0, 1280, 800)];
    assert_eq!(clamp_to(&rects, at(640.0, 400.0)), at(640.0, 400.0));
    assert_eq!(clamp_to(&rects, at(-50.0, 900.0)), at(0.0, 799.0));
    assert_eq!(clamp_to(&rects, at(5000.0, -3.0)), at(1279.0, 0.0));
}

#[test]
fn clamp_goes_to_the_nearest_output() {
    let rects = [rect(0, 0, 1280, 800), rect(1280, 0, 1920, 1080)];
    // Under the short output, nearer its bottom edge than the tall one's side.
    assert_eq!(clamp_to(&rects, at(100.0, 900.0)), at(100.0, 799.0));
    // Under the short output but beside the tall one.
    assert_eq!(clamp_to(&rects, at(1270.0, 1000.0)), at(1280.0, 1000.0));
}

#[test]
fn union_spans_every_output() {
    assert_eq!(union(&[]), None);
    assert_eq!(union(&[rect(0, 0, 1280, 800)]), Some(rect(0, 0, 1280, 800)));
    assert_eq!(union(&[rect(0, 0, 1280, 800), rect(1280, 0, 1920, 1080)]), Some(rect(0, 0, 3200, 1080)));
}

#[test]
fn crtcs_go_first_come_first_served() {
    assert_eq!(assign_crtcs::<u32>(&[]), Vec::<Option<u32>>::new());
    assert_eq!(assign_crtcs(&[vec![1, 2], vec![1, 2]]), vec![Some(1), Some(2)]);
    assert_eq!(assign_crtcs(&[vec![1], vec![1]]), vec![Some(1), None]);
    assert_eq!(assign_crtcs(&[vec![1, 2], vec![1], vec![3]]), vec![Some(1), None, Some(3)]);
}

#[test]
fn specs_parse_size_and_scale() {
    assert_eq!(parse_output_spec("1280x800@1"), Ok(OutputSpec { width: 1280, height: 800, scale: 1.0 }));
    assert_eq!(parse_output_spec(" 1920x1080@1.5 "), Ok(OutputSpec { width: 1920, height: 1080, scale: 1.5 }));
    assert_eq!(parse_output_spec("640X480"), Ok(OutputSpec { width: 640, height: 480, scale: 1.0 }));
    assert!(parse_output_spec("1280").is_err());
    assert!(parse_output_spec("0x800").is_err());
    assert!(parse_output_spec("1280x800@0").is_err());
    assert!(parse_output_spec("1280x800@big").is_err());
}

#[test]
fn spec_lists_keep_the_good_entries() {
    let (specs, errors) = parse_output_specs("1280x800@1, 1920x1080@1.5");
    assert_eq!(specs.len(), 2);
    assert!(errors.is_empty());
    let (specs, errors) = parse_output_specs("800x600, nonsense, ");
    assert_eq!(specs, vec![OutputSpec { width: 800, height: 600, scale: 1.0 }]);
    assert_eq!(errors.len(), 1);
    assert_eq!(parse_output_specs(""), (vec![], vec![]));
}

#[test]
fn outputs_line_up_left_to_right() {
    assert_eq!(next_position(&[]), Point::from((0, 0)));
    assert_eq!(next_position(&[rect(0, 0, 1280, 800)]), Point::from((1280, 0)));
    assert_eq!(next_position(&[rect(0, 0, 1280, 800), rect(1280, 0, 1920, 1080)]), Point::from((3200, 0)));
}

#[test]
fn without_positions_the_layout_is_left_to_right() {
    let got = layout(&[(None, (1280, 800)), (None, (1920, 1080)), (None, (800, 600))]);
    assert_eq!(got, vec![Point::from((0, 0)), Point::from((1280, 0)), Point::from((3200, 0))]);
}

#[test]
fn wanted_positions_go_first_and_the_rest_line_up_after_them() {
    let wanted = |x: i32, y: i32| Some(Point::from((x, y)));
    // A portrait screen at the left, a wide one beside it lower down, the panel unplaced.
    let got = layout(&[(None, (1920, 1200)), (wanted(0, 0), (1080, 1920)), (wanted(1080, 480), (3440, 1440))]);
    assert_eq!(got, vec![Point::from((4520, 0)), Point::from((0, 0)), Point::from((1080, 480))]);
    let got = layout(&[(wanted(-1920, 200), (1920, 1080)), (None, (1280, 800))]);
    assert_eq!(got[1], Point::from((0, 200)));
}

#[test]
fn nested_names_count_from_one() {
    assert_eq!(nested_name(1), "nested");
    assert_eq!(nested_name(2), "nested-2");
}

#[test]
fn the_laptop_panel_is_internal() {
    assert!(is_internal("eDP-1"));
    assert!(is_internal("LVDS-1"));
    assert!(!is_internal("DP-1"));
    assert!(!is_internal("HDMI-A-1"));
}

#[test]
fn covered_share_of_the_screen() {
    use cgmath::{Point3, Vector3};
    let mut camera = Camera::new(1.0);
    camera.eye = Point3::new(0.0, 0.0, 10.0);
    camera.target = Point3::new(0.0, 0.0, 0.0);
    camera.up = Vector3::unit_y();
    let vp = camera.build_view_projection_matrix();
    let small = Matrix4::from_scale(0.5);
    let big = Matrix4::from_scale(1.0);
    let (a, b) = (quad_view_fraction(small, vp), quad_view_fraction(big, vp));
    assert!(a > 0.0 && (b / a - 4.0).abs() < 0.01, "a quad twice as wide covers four times as much ({a} vs {b})");
    assert_eq!(quad_view_fraction(Matrix4::from_translation(Vector3::new(500.0, 0.0, 0.0)), vp), 0.0);
    // Filling the view and beyond is all of it.
    assert!((quad_view_fraction(Matrix4::from_scale(1000.0), vp) - 1.0).abs() < 1e-4);
}

fn looking_down_z() -> Camera {
    use cgmath::{Point3, Vector3};
    let mut camera = Camera::new(1.0);
    camera.eye = Point3::new(0.0, 0.0, 10.0);
    camera.target = Point3::new(0.0, 0.0, 0.0);
    camera.up = Vector3::unit_y();
    camera
}

#[test]
fn wholly_in_view_needs_every_corner() {
    let vp = looking_down_z().build_view_projection_matrix();
    assert!(quad_wholly_in_view(Matrix4::from_scale(1.0), vp));
    // Half off the right edge: in view, not wholly.
    let edge = Matrix4::from_translation(Vector3::new(4.0, 0.0, 0.0)) * Matrix4::from_scale(2.0);
    assert!(quad_in_view(edge, vp) && !quad_wholly_in_view(edge, vp));
    assert!(!quad_wholly_in_view(Matrix4::from_scale(1000.0), vp));
}

#[test]
fn a_stranded_quad_is_pulled_only_as_far_as_it_must() {
    let camera = looking_down_z();
    let vp = camera.build_view_projection_matrix();
    let from = Vector3::new(30.0, 0.0, 0.0);
    let to = focus_at_depth(&camera, from);
    assert_eq!(to, Vector3::new(0.0, 0.0, 0.0));
    let model = |p: Vector3<f32>| Matrix4::from_translation(p);
    let at = pull_into_view(from, to, vp, model);
    assert!(quad_wholly_in_view(model(at), vp), "it lands wholly in view");
    assert!(at.x > 1.0, "it stops at the edge, not the centre ({at:?})");
    assert!(!quad_wholly_in_view(model(at + Vector3::new(30.0 / 32.0, 0.0, 0.0)), vp), "one step less is not enough");
    // Too big to ever fit: it goes to the focus.
    let huge = |p: Vector3<f32>| Matrix4::from_translation(p) * Matrix4::from_scale(1000.0);
    assert_eq!(pull_into_view(from, to, vp, huge), to);
}

#[test]
fn the_focus_keeps_the_depth() {
    let camera = looking_down_z();
    assert_eq!(focus_at_depth(&camera, Vector3::new(7.0, -3.0, 4.0)), Vector3::new(0.0, 0.0, 4.0));
}

#[test]
fn the_configured_connector_then_the_panel_go_first() {
    assert_eq!(primary_rank("HDMI-A-1", "HDMI-A-1"), 0);
    assert_eq!(primary_rank("hdmi-a-1", "HDMI-A-1"), 0);
    assert_eq!(primary_rank("eDP-1", "auto"), 1);
    assert_eq!(primary_rank("eDP-1", "DP-1"), 1);
    assert_eq!(primary_rank("DP-1", "auto"), 2);
    assert_eq!(primary_rank("nested", "auto"), 1);
    assert_eq!(primary_rank("nested-2", "auto"), 2);
    assert!(is_panel("nested") && is_panel("eDP-1") && !is_panel("nested-2") && !is_panel("DP-1"));
}

fn ray_dir(camera: &Camera, ndc_x: f32, ndc_y: f32) -> Vector3<f32> {
    use cgmath::{InnerSpace, SquareMatrix};
    let inv = camera.build_view_projection_matrix().invert().unwrap();
    let at = |z: f32| {
        let v = inv * Vector4::new(ndc_x, ndc_y, z, 1.0);
        Vector3::new(v.x / v.w, v.y / v.w, v.z / v.w)
    };
    (at(1.0) - at(0.0)).normalize()
}

fn slice(primary: &Camera, primary_rect: Rectangle<i32, Logical>, rect: Rectangle<i32, Logical>) -> Camera {
    let mut camera = *primary;
    camera.set_aspect(rect.size.w as f32 / rect.size.h as f32);
    camera.lens = model_lens(OutputModel::Continuous, primary.fovy, primary_rect, rect, false);
    camera
}

#[test]
fn the_primary_slice_is_the_symmetric_frustum() {
    let mut camera = looking_down_z();
    camera.set_aspect(1920.0 / 1080.0);
    let lens = lens_for(camera.fovy, [0.0, 0.0, 1920.0, 1080.0], [0.0, 0.0, 1920.0, 1080.0]);
    let sym = symmetric_lens(camera.fovy, camera.aspect);
    assert!(lens.iter().zip(sym).all(|(a, b)| (a - b).abs() < 1e-6), "{lens:?} vs {sym:?}");
    let plain = camera.build_view_projection_matrix();
    camera.lens = Some(lens);
    let sliced = camera.build_view_projection_matrix();
    for c in 0..4 {
        for r in 0..4 {
            assert!((plain[c][r] - sliced[c][r]).abs() < 1e-4, "projection differs at [{c}][{r}]");
        }
    }
}

#[test]
fn rays_carry_on_across_the_seam() {
    let mut primary = looking_down_z();
    primary.set_aspect(1920.0 / 1080.0);
    let left = rect(0, 0, 1920, 1080);
    let right = slice(&primary, left, rect(1920, 0, 1280, 720));
    for y in [0.9_f32, 0.0, -0.3] {
        // The primary's right edge at height y; the same row on the smaller screen, top-aligned.
        let row = (1.0 - y) / 2.0 * 1080.0;
        let ndc_y = 1.0 - row / 720.0 * 2.0;
        if ndc_y < -1.0 {
            continue;
        }
        let (a, b) = (ray_dir(&primary, 1.0, y), ray_dir(&right, -1.0, ndc_y));
        assert!((a - b).magnitude() < 1e-4, "the seam jumps at y {y}: {a:?} vs {b:?}");
    }
}

#[test]
fn a_logical_pixel_is_the_same_angle_on_every_screen() {
    let mut primary = looking_down_z();
    primary.set_aspect(1920.0 / 1080.0);
    let [l, r, ..] = model_lens(OutputModel::Continuous, primary.fovy, rect(0, 0, 1920, 1080), rect(1920, 0, 1280, 720), false).unwrap();
    let [pl, pr, ..] = symmetric_lens(primary.fovy, primary.aspect);
    assert!(((r - l) / 1280.0 - (pr - pl) / 1920.0).abs() < 1e-7);
    assert!((l - pr).abs() < 1e-6, "the slice starts where the primary ends");
}

#[test]
fn mirror_and_the_primary_get_no_lens() {
    let (p, o) = (rect(0, 0, 1920, 1080), rect(1920, 0, 1920, 1080));
    assert!(model_lens(OutputModel::Mirror, 45.0, p, o, false).is_none());
    assert!(model_lens(OutputModel::Continuous, 45.0, p, p, true).is_none());
    assert!(model_lens(OutputModel::Independent, 45.0, p, o, false).is_some());
}

#[test]
fn the_focus_follows_an_off_axis_lens() {
    let mut primary = looking_down_z();
    primary.set_aspect(1.0);
    let side = slice(&primary, rect(0, 0, 1000, 1000), rect(1000, 0, 1000, 1000));
    let focus = focus_at_depth(&side, Vector3::new(0.0, 0.0, 0.0));
    // The side screen's centre, ten units ahead, is one primary-width to the right.
    let t = (45.0_f32.to_radians() / 2.0).tan();
    assert!((focus - Vector3::new(2.0 * t * 10.0, 0.0, 0.0)).magnitude() < 1e-4, "{focus:?}");
    let centre = ray_dir(&side, 0.0, 0.0);
    assert!((centre - (focus - Vector3::new(0.0, 0.0, 10.0)).normalize()).magnitude() < 1e-4);
}

#[test]
fn mixed_scales_line_up_in_logical_units() {
    assert_eq!(logical_size((2880, 1800), 2.0), (1440, 900));
    assert_eq!(logical_size((1920, 1080), 1.25), (1536, 864));
    assert_eq!(logical_size((960, 720), 1.5), (640, 480));
    assert_eq!(logical_size((800, 600), 1.0), (800, 600));
    // A 2x panel and a 1x monitor: the monitor starts where the panel's logical width ends.
    let got = layout(&[(None, logical_size((2880, 1800), 2.0)), (None, logical_size((1920, 1080), 1.0))]);
    assert_eq!(got, vec![Point::from((0, 0)), Point::from((1440, 0))]);
}
