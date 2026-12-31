use super::*;
use cgmath::{Deg, One, Rotation3};

const UPP: f32 = 1.0 / 1000.0;

fn reclined() -> WindowPlane {
    WindowPlane { rotation: Quaternion::from_angle_x(Deg(-45.0)), units_per_px: (UPP, UPP) }
}

fn facing() -> WindowPlane {
    WindowPlane { rotation: Quaternion::one(), units_per_px: (UPP, UPP) }
}

fn close(a: Vector3<f32>, b: Vector3<f32>) -> bool {
    (a - b).magnitude() < 1e-5
}

fn ray_through(eye: Vector3<f32>, point: Vector3<f32>) -> Ray {
    Ray { origin: eye, direction: (point - eye).normalize() }
}

fn edges(left: bool, right: bool, top: bool, bottom: bool) -> Edges {
    Edges { left, right, top, bottom }
}

/// The pointer is a ray from an off-axis eye; on a reclined window its screen travel
/// is foreshortened, but the plane delta must still be the pixels moved on the window.
#[test]
fn plane_delta_is_window_pixels_on_a_reclined_window_seen_off_axis() {
    for plane in [facing(), reclined()] {
        let centre = Vector3::new(0.3, -0.2, -0.5);
        let eye = Vector3::new(-0.4, 0.9, 3.0);
        let buffer = (800.0, 600.0);
        let p0 = plane.point(centre, buffer, (780.0, 590.0));
        let p1 = plane.point(centre, buffer, (900.0, 650.0));
        let h0 = plane.hit(centre, &ray_through(eye, p0)).expect("start ray hits");
        let h1 = plane.hit(centre, &ray_through(eye, p1)).expect("end ray hits");
        let (dx, dy) = plane.pixel_delta(h0, h1);
        assert!((dx - 120.0).abs() < 0.05, "dx {dx}");
        // 60 px down the buffer is 60 px down the window's own Y.
        assert!((dy + 60.0).abs() < 0.05, "dy {dy}");
    }
}

#[test]
fn each_edge_grows_the_way_it_is_pulled() {
    let start = (800, 600);
    let none = (0, 0);
    // Pulled right and up by (50, 30) pixels on the window.
    let d = (50.0, 30.0);
    assert_eq!(resized(start, edges(false, true, false, false), d, none, none), (850, 600));
    assert_eq!(resized(start, edges(true, false, false, false), d, none, none), (750, 600));
    assert_eq!(resized(start, edges(false, false, true, false), d, none, none), (800, 630));
    assert_eq!(resized(start, edges(false, false, false, true), d, none, none), (800, 570));
    assert_eq!(resized(start, edges(false, true, true, false), d, none, none), (850, 630));
    assert_eq!(resized(start, edges(true, false, false, true), d, none, none), (750, 570));
    assert_eq!(resized(start, edges(true, false, true, false), d, none, none), (750, 630));
    assert_eq!(resized(start, edges(false, true, false, true), d, none, none), (850, 570));
}

#[test]
fn sizes_clamp_to_the_clients_limits_and_one_pixel() {
    let e = edges(false, true, false, true);
    assert_eq!(resized((800, 600), e, (-5000.0, 5000.0), (0, 0), (0, 0)), (1, 1));
    assert_eq!(resized((800, 600), e, (-5000.0, 5000.0), (300, 200), (0, 0)), (300, 200));
    assert_eq!(resized((800, 600), e, (5000.0, -5000.0), (0, 0), (1024, 768)), (1024, 768));
    // A zero limit on one axis leaves that axis free.
    assert_eq!(resized((800, 600), e, (5000.0, -100.0), (0, 0), (0, 650)), (5800, 650));
}

fn anchored(plane: WindowPlane, e: Edges, before: (Rectangle<i32, Logical>, (f32, f32)), after: (Rectangle<i32, Logical>, (f32, f32))) {
    let centre = Vector3::new(0.1, -0.2, -0.5);
    let anchor = plane.point(centre, before.1, anchor_px(e, before.0));
    let moved = plane.centre_for(anchor, after.1, anchor_px(e, after.0));
    let again = plane.point(moved, after.1, anchor_px(e, after.0));
    assert!(close(again, anchor), "{again:?} vs {anchor:?}");
    // The anchor stays in the window's plane: the centre only moved along it.
    assert!((moved - centre).dot(plane.normal()).abs() < 1e-6);
}

#[test]
fn the_opposite_edge_stays_put_on_a_reclined_window() {
    let rect = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
    // Right edge: the left edge is the anchor.
    anchored(reclined(), edges(false, true, false, false),
        (rect(0, 0, 800, 600), (800.0, 600.0)), (rect(0, 0, 1000, 600), (1000.0, 600.0)));
    // Left edge: the right edge is the anchor.
    anchored(reclined(), edges(true, false, false, false),
        (rect(0, 0, 800, 600), (800.0, 600.0)), (rect(0, 0, 640, 600), (640.0, 600.0)));
    // Top-left corner: the bottom-right corner is the anchor.
    anchored(reclined(), edges(true, false, true, false),
        (rect(0, 0, 800, 600), (800.0, 600.0)), (rect(0, 0, 900, 700), (900.0, 700.0)));
    // A CSD shadow: geometry inset 20 px in a larger buffer.
    anchored(reclined(), edges(true, false, true, false),
        (rect(20, 20, 800, 600), (840.0, 640.0)), (rect(20, 20, 1000, 750), (1040.0, 790.0)));
    anchored(facing(), edges(false, true, false, true),
        (rect(20, 20, 800, 600), (840.0, 640.0)), (rect(20, 20, 500, 400), (540.0, 440.0)));
}

#[test]
fn a_right_grab_moves_the_centre_half_the_growth_along_the_window() {
    let plane = reclined();
    let centre = Vector3::new(0.0, 0.0, 0.0);
    let e = edges(false, true, false, false);
    let rect = |w| Rectangle::new((0, 0).into(), (w, 600).into());
    let anchor = plane.point(centre, (800.0, 600.0), anchor_px(e, rect(800)));
    let moved = plane.centre_for(anchor, (1000.0, 600.0), anchor_px(e, rect(1000)));
    let right = plane.rotation * Vector3::unit_x();
    assert!(close(moved - centre, right * 100.0 * UPP), "{:?}", moved - centre);
}

#[test]
fn corner_cursors_name_the_corner() {
    assert_eq!(Edges::from_xdg(ResizeEdge::TopLeft).unwrap().cursor(), CursorIcon::NwResize);
    assert_eq!(Edges::from_xdg(ResizeEdge::BottomRight).unwrap().cursor(), CursorIcon::SeResize);
    assert_eq!(Edges::from_xdg(ResizeEdge::Left).unwrap().cursor(), CursorIcon::WResize);
    assert_eq!(Edges::from_xdg(ResizeEdge::Top).unwrap().cursor(), CursorIcon::NResize);
    assert!(Edges::from_xdg(ResizeEdge::None).is_none());
}

#[test]
fn a_window_that_states_no_frame_is_as_large_as_all_its_parts() {
    let rect = |x: i32, y: i32, w: i32, h: i32| Rectangle::<i32, Logical>::new((x, y).into(), (w, h).into());
    assert_eq!(bounds((800, 575), [].into_iter()), rect(0, 0, 800, 575));
    let title_bar = ((0, -25), (800, 25));
    assert_eq!(bounds((800, 575), [title_bar].into_iter()), rect(0, -25, 800, 600));
    let inside = ((100, 100), (50, 50));
    assert_eq!(bounds((800, 575), [title_bar, inside].into_iter()), rect(0, -25, 800, 600));
}
