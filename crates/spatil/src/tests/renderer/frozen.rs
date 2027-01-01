use super::*;
use cgmath::{Deg, Point3, perspective};

#[test]
fn what_comes_nearer_stays_at_its_spot() {
    let eye = Vector3::new(1.0, 2.0, 5.0);
    let centre = Vector3::new(-2.0, 0.5, -3.0);
    let screen = perspective(Deg(60.0), 1.6, 0.1, 100.0) * Matrix4::look_at_rh(Point3::from_vec(eye), Point3::new(0.0, 1.0, 0.0), Vector3::unit_y());
    for corner in [centre, centre + Vector3::new(0.8, -0.3, 0.4), centre - Vector3::new(0.8, -0.3, 0.4)] {
        let (was, is) = (screen * corner.extend(1.0), screen * nearer(eye, centre) * corner.extend(1.0));
        assert!((was.x / was.w - is.x / is.w).abs() < 1e-4 && (was.y / was.w - is.y / is.w).abs() < 1e-4);
        assert!(is.z / is.w < was.z / was.w && is.w < was.w - 2.0 * POPUP_LIFT, "{} to {}", was.w, is.w);
    }
}
