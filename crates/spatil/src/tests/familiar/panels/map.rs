use super::*;

fn near(a: [f32; 4], b: [f32; 4], tol: f32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol)
}

#[test]
fn the_first_pose_is_the_designs() {
    // Map.spec.json, card-relative: the well at (16, 64).
    let m = floor([16.0, 64.0], MapPose::default());
    let f = css3d::bounds(&m.corners(300.0, 300.0));
    assert!(near(f, [7.75, 100.85, 399.08, 245.76], 0.1), "floor {f:?}");
    let s = standing(&m, [156.0, 52.0], 0.0, [48.0, 32.0]);
    let w = css3d::bounds(&s.corners(48.0, 32.0));
    assert!(near(w, [158.28, 113.06, 40.29, 33.91], 0.1), "a Workbench window {w:?}");
    let s = standing(&m, [262.0, 110.0], 70.0, [38.0, 26.0]);
    let w = css3d::bounds(&s.corners(38.0, 26.0));
    assert!(near(w, [268.69, 131.41, 28.89, 34.24], 0.1), "Mail {w:?}");
}

#[test]
fn labels_unproject_onto_the_floor_and_back() {
    let m = floor([16.0, 64.0], MapPose::default());
    let a = unproject(&m, [166.0, 86.0]);
    let p = m.project(a[0], a[1]);
    assert!((p[0] - 166.0).abs() < 1e-3 && (p[1] - 86.0).abs() < 1e-3, "{p:?}");
}

#[test]
fn turning_moves_the_model() {
    let a = floor([16.0, 64.0], MapPose::default());
    let b = floor([16.0, 64.0], MapPose { yaw: 30.0, zoom: 1.0 });
    assert_ne!(a.corners(300.0, 300.0), b.corners(300.0, 300.0));
}
