use super::*;
use cgmath::Zero;

fn ray(origin: [f32; 3], direction: [f32; 3]) -> Ray {
    Ray { origin: origin.into(), direction: Vector3::from(direction).normalize() }
}

fn contact(kind: ContactKind, point: [f32; 3], normal: [f32; 3], depth: f32) -> Contact {
    Contact { kind, point: point.into(), normal: normal.into(), depth, local: None, ray: ray([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]) }
}

#[test]
fn a_normal_is_turned_toward_the_eye() {
    let r = ray([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]);
    assert_eq!(toward_eye(Vector3::unit_z(), &r), Vector3::unit_z());
    assert_eq!(toward_eye(-Vector3::unit_z(), &r), Vector3::unit_z());
}

#[test]
fn a_window_opens_where_the_ray_lands() {
    let focal = Some(Vector3::new(0.5, 0.2, 0.0));
    // Nothing hit: the focal plane.
    let c = contact(ContactKind::Focal, [0.5, 0.2, 0.0], [0.0, 0.0, 1.0], 3.0);
    assert_eq!(spawn_point(&c, focal, 3.0, 0.3), Vector3::new(0.5, 0.2, 0.0));
    // A window: just in front of it, toward the eye.
    let c = contact(ContactKind::Surface(hecs::Entity::DANGLING), [0.0, 0.0, -1.0], [0.0, 0.0, 1.0], 4.0);
    let p = spawn_point(&c, focal, 3.0, 0.3);
    assert!(p.z > -1.0 && p.x == 0.0 && p.y == 0.0, "{p:?}");
    // The floor: standing on it, its centre half a window above.
    let c = contact(ContactKind::Floor, [0.4, -0.6, -1.0], [0.0, 1.0, 0.0], 4.0);
    let p = spawn_point(&c, focal, 3.0, 0.3);
    assert!((p.y - (-0.6 + 0.3 + FLOOR_GAP)).abs() < 1e-6 && p.x == 0.4 && p.z == -1.0, "{p:?}");
    // A floor point far off (near the horizon) opens on the focal plane instead.
    let c = contact(ContactKind::Floor, [0.0, -0.6, -40.0], [0.0, 1.0, 0.0], 43.0);
    assert_eq!(spawn_point(&c, focal, 3.0, 0.3), focal.unwrap());
    // Over the shell: the focal plane.
    let c = contact(ContactKind::Overlay, [9.0, 9.0, 9.0], [0.0, 0.0, 1.0], 3.0);
    assert_eq!(spawn_point(&c, focal, 3.0, 0.3), focal.unwrap());
    let _ = Vector3::<f32>::zero();
}
