use super::*;

#[test]
fn an_upright_cursor_puts_its_hotspot_on_the_pointer() {
    let d = CursorDraw::upright(CursorSource::Theme("x".into()), (100.0, 50.0), (24.0, 24.0), (4.0, 2.0));
    assert_eq!(d.corners, [[96.0, 48.0], [120.0, 48.0], [120.0, 72.0], [96.0, 72.0]]);
}

#[test]
fn turning_and_shrinking_keep_the_hotspot_fixed() {
    let d = CursorDraw::posed(CursorSource::Theme("x".into()), (10.0, 10.0), (20.0, 20.0), (0.0, 0.0), 1.0, 0.5, 1.0);
    assert_eq!(d.corners[0], [10.0, 10.0]);
    let edge = (d.corners[1][0] - 10.0).hypot(d.corners[1][1] - 10.0);
    assert!((edge - 10.0).abs() < 1e-4, "{edge}");
}

#[test]
fn a_surface_facing_the_eye_gives_the_screen_basis() {
    let (r, u, lean) = lean_basis(Vector3::unit_z(), Vector3::unit_z(), Vector3::unit_y(), Vector3::unit_x());
    assert!((r - Vector3::unit_x()).magnitude() < 1e-5 && (u - Vector3::unit_y()).magnitude() < 1e-5 && lean < 1e-3);
}

#[test]
fn the_lean_follows_a_reclined_surface_up_to_its_limit() {
    // A window reclined 30°: the cursor leans 30°, its up running up the glass.
    let n = Vector3::new(0.0, 30f32.to_radians().sin(), 30f32.to_radians().cos());
    let (_, u, lean) = lean_basis(n, Vector3::unit_z(), Vector3::unit_y(), Vector3::unit_x());
    assert!((lean - 30.0).abs() < 1e-3 && u.dot(n).abs() < 1e-5 && u.y > 0.8);
    // The floor seen at a grazing angle: held to MAX_LEAN_DEG.
    let toward = Vector3::new(0.0, 10f32.to_radians().sin(), 10f32.to_radians().cos());
    let (r, u, lean) = lean_basis(Vector3::unit_y(), toward, Vector3::unit_y(), Vector3::unit_x());
    let plane = r.cross(u).normalize();
    let off = plane.dot(toward).clamp(-1.0, 1.0).acos().to_degrees();
    assert!((lean - MAX_LEAN_DEG).abs() < 1e-3 && (off - MAX_LEAN_DEG).abs() < 0.05, "lean {lean}, off {off}");
}

#[test]
fn the_hotspot_sits_on_the_contact() {
    let p = Vector3::new(1.0, 2.0, 3.0);
    let c = world_corners(p, Vector3::unit_x(), Vector3::unit_y(), (24.0, 24.0), (0.0, 0.0), 0.01);
    assert_eq!(c[0], p);
    assert!((c[2] - (p + Vector3::new(0.24, -0.24, 0.0))).magnitude() < 1e-5);
}

#[test]
fn nearer_is_a_little_bigger_and_bounded() {
    assert_eq!(depth_factor(3.0, 3.0), 1.0);
    assert!(depth_factor(1.5, 3.0) > 1.0 && depth_factor(1.5, 3.0) < 1.25);
    assert_eq!(depth_factor(0.01, 3.0), 1.25);
    assert_eq!(depth_factor(300.0, 3.0), 0.8);
}

#[test]
fn a_point_projects_to_output_pixels() {
    let vp = Matrix4::from_scale(1.0);
    assert_eq!(project(&vp, Vector3::new(0.0, 0.0, 0.5), (800.0, 600.0)), Some([400.0, 300.0]));
    assert_eq!(project(&vp, Vector3::new(-1.0, 1.0, 0.5), (800.0, 600.0)), Some([0.0, 0.0]));
}
