use super::*;
use cgmath::{Deg, Point3, Quaternion, Rotation3};

fn camera() -> (Matrix4<f32>, Matrix4<f32>) {
    let view = Matrix4::look_at_rh(Point3::new(0.3, 0.4, 3.0), Point3::new(0.0, 0.0, 0.0), Vector3::unit_y());
    let proj = cgmath::perspective(Deg(45.0), 16.0 / 9.0, 0.1, 100.0);
    let vp = proj * view;
    (vp, vp.invert().unwrap())
}

fn window(rotation: Quaternion<f32>) -> Matrix4<f32> {
    Matrix4::from_translation(Vector3::new(0.2, -0.1, -0.5))
        * Matrix4::from(rotation)
        * Matrix4::from_nonuniform_scale(0.8, 0.6, 1.0)
}

const SCREEN: (f64, f64) = (1920.0, 1080.0);
const SURFACE: (f64, f64) = (800.0, 600.0);

#[test]
fn surface_points_round_trip_through_the_screen() {
    let (vp, inverse) = camera();
    let turned = Quaternion::from_angle_y(Deg(35.0)) * Quaternion::from_angle_x(Deg(-45.0));
    for rotation in [Quaternion::from_angle_y(Deg(0.0)), turned] {
        let model = window(rotation);
        for at in [(0.0, 0.0), (400.0, 300.0), (799.0, 10.0), (-120.0, 650.0)] {
            let at = Point::<f64, Logical>::from(at);
            let screen = surface_to_screen(model, vp, SURFACE, SCREEN, at).expect("in front of the camera");
            let back = screen_to_surface(model, inverse, SURFACE, SCREEN, screen).expect("meets the plane");
            assert!((back.x - at.x).abs() < 0.1 && (back.y - at.y).abs() < 0.1, "{at:?} -> {screen:?} -> {back:?}");
        }
    }
}

#[test]
fn a_point_outside_the_region_clamps_to_its_nearest_edge() {
    let mut region = RegionAttributes::default();
    region.rects.push((RectangleKind::Add, Rectangle::new((100, 100).into(), (200, 100).into())));
    let inside = Point::<f64, Logical>::from((150.0, 150.0));
    assert_eq!(region_clamp(inside, Some(&region), (800, 600)), inside);
    assert_eq!(region_clamp((500.0, 150.0).into(), Some(&region), (800, 600)), (299.5, 150.0).into());
    assert_eq!(region_clamp((0.0, 0.0).into(), Some(&region), (800, 600)), (100.0, 100.0).into());
    assert_eq!(region_clamp((-5.0, 900.0).into(), None, (800, 600)), (0.0, 599.5).into());
}

#[test]
fn a_turned_window_confines_to_its_projected_outline() {
    let (vp, inverse) = camera();
    let model = window(Quaternion::from_angle_y(Deg(40.0)));
    let right_edge = surface_to_screen(model, vp, SURFACE, SCREEN, (800.0, 300.0).into()).unwrap();
    let outside: Point<f64, Logical> = (right_edge.x + 200.0, right_edge.y).into();
    let local = screen_to_surface(model, inverse, SURFACE, SCREEN, outside).unwrap();
    assert!(local.x > 800.0, "{local:?}");
    let clamped = region_clamp(local, None, (800, 600));
    let on_screen = surface_to_screen(model, vp, SURFACE, SCREEN, clamped).unwrap();
    let again = screen_to_surface(model, inverse, SURFACE, SCREEN, on_screen).unwrap();
    assert!((again.x - 799.5).abs() < 0.1, "{again:?}");
    assert!((0.0..600.0).contains(&again.y), "{again:?}");
}
