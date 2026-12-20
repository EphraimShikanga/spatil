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
