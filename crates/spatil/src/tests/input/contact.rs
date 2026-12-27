use super::*;

fn ray(origin: [f32; 3], direction: [f32; 3]) -> Ray {
    Ray { origin: origin.into(), direction: Vector3::from(direction).normalize() }
}

#[test]
fn a_normal_is_turned_toward_the_eye() {
    let r = ray([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]);
    assert_eq!(toward_eye(Vector3::unit_z(), &r), Vector3::unit_z());
    assert_eq!(toward_eye(-Vector3::unit_z(), &r), Vector3::unit_z());
}
