use super::*;
use cgmath::{One, Rotation3};
use smithay::reexports::wayland_server::backend::ObjectId;

fn scene() -> (World, Vec<Entity>) {
    let mut world = World::new();
    // origin, right, far-right, up, left
    let positions = [(0.0, 0.0), (1.0, 0.0), (5.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];
    let entities = positions.iter().map(|_| world.spawn(())).collect();
    (world, entities)
}

fn at(entities: &[Entity], coords: &[(f32, f32)]) -> Vec<(Entity, (f32, f32))> {
    entities[1..].iter().copied().zip(coords[1..].iter().copied()).collect()
}

const COORDS: [(f32, f32); 5] =
    [(0.0, 0.0), (1.0, 0.0), (5.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];

#[test]
fn picks_the_nearest_window_on_the_requested_axis() {
    let (_world, e) = scene();
    let candidates = at(&e, &COORDS);
    assert_eq!(pick_in_direction(COORDS[0], &candidates, Direction::Right), Some(e[1]));
    assert_eq!(pick_in_direction(COORDS[0], &candidates, Direction::Up), Some(e[3]));
    assert_eq!(pick_in_direction(COORDS[0], &candidates, Direction::Left), Some(e[4]));
}

#[test]
fn straight_ahead_beats_nearer_but_off_axis() {
    let (mut world, _) = scene();
    let ahead = world.spawn(());
    let sideways = world.spawn(());
    // `sideways` is closer in a straight line but almost 45 degrees off.
    let candidates = [(ahead, (3.0, 0.0)), (sideways, (1.4, 1.4))];
    assert_eq!(pick_in_direction((0.0, 0.0), &candidates, Direction::Right), Some(ahead));
}

#[test]
fn wraps_around_when_nothing_lies_that_way() {
    let (_world, e) = scene();
    // Everything is to the right of the far-right window, so going right from
    // it wraps to the furthest window the other way rather than dead-ending.
    let candidates: Vec<_> = [0, 1, 3, 4]
        .iter()
        .map(|&i| (e[i], COORDS[i]))
        .collect();
    assert_eq!(pick_in_direction(COORDS[2], &candidates, Direction::Right), Some(e[4]));
}

#[test]
fn an_empty_scene_has_nothing_to_focus() {
    assert_eq!(pick_in_direction((0.0, 0.0), &[], Direction::Left), None);
}

/// An 800x600 window whose quad is the buffer size in world units.
fn root() -> (Vector3<f32>, Quaternion<f32>, Vector3<f32>, (u32, u32)) {
    (
        Vector3::new(0.0, 0.0, 0.0),
        Quaternion::one(),
        Vector3::new(0.8, 0.6, 1.0),
        (800, 600),
    )
}

fn pose(
    offset: (i32, i32),
    size: (u32, u32),
    layer: f32,
) -> (Vector3<f32>, Vector3<f32>) {
    let (translation, rotation, scale, root_size) = root();
    popup_pose(translation, rotation, scale, root_size, size, offset, layer)
        .expect("both sides have committed")
}

#[test]
fn a_popup_lands_where_the_protocol_offset_puts_it_on_the_window() {
    // A 200x100 menu at the window's top-left corner: its centre sits a tenth of the
    // window in from the left edge and a twelfth down from the top.
    let (translation, scale) = pose((0, 0), (200, 100), 1.0);
    assert!((translation.x - (-0.3)).abs() < 1e-5, "{translation:?}");
    assert!((translation.y - 0.25).abs() < 1e-5, "{translation:?}");
    assert!((scale.x - 0.2).abs() < 1e-5, "{scale:?}");
    assert!((scale.y - 0.1).abs() < 1e-5, "{scale:?}");

    // Centred on the window: dead centre, whatever the popup's own size.
    let (centered, _) = pose((300, 250), (200, 100), 1.0);
    assert!(centered.x.abs() < 1e-5 && centered.y.abs() < 1e-5, "{centered:?}");
}

#[test]
fn each_popup_level_stacks_further_toward_the_viewer() {
    let (menu, _) = pose((0, 0), (200, 100), 1.0);
    let (submenu, _) = pose((0, 0), (200, 100), 2.0);
    assert!(menu.z > 0.0, "a popup sits in front of its window, not in it");
    assert!(submenu.z > menu.z, "{submenu:?} should stack over {menu:?}");
}

#[test]
fn a_subsurface_below_its_window_sits_behind_it_and_one_above_in_front() {
    let below = Popup { root: Entity::DANGLING, depth: 0, offset: (0, 0), sub: Some(sub(0, -1)) };
    let above = Popup { root: Entity::DANGLING, depth: 0, offset: (0, 0), sub: Some(sub(0, 2)) };
    let menu = Popup { root: Entity::DANGLING, depth: 0, offset: (0, 0), sub: None };
    let (behind, _) = pose((0, 0), (200, 100), below.layer());
    let (front, _) = pose((0, 0), (200, 100), above.layer());
    let (over, _) = pose((0, 0), (200, 100), menu.layer());
    assert!(behind.z < 0.0 && front.z > 0.0, "{behind:?} {front:?}");
    assert!(over.z > front.z, "a menu stays over the window's subsurfaces");
    let far = Popup { root: Entity::DANGLING, depth: 0, offset: (0, 0), sub: Some(sub(0, 99)) };
    assert!(far.layer() < menu.layer(), "places past the band share its edge");
    let on_menu = Popup { root: Entity::DANGLING, depth: 0, offset: (0, 0), sub: Some(sub(1, -1)) };
    assert!(on_menu.layer() > front.z / POPUP_LIFT, "a menu's subsurface stays with the menu");
}

fn sub(level: u32, place: i32) -> crate::scene::components::Sublayer {
    crate::scene::components::Sublayer { carrier: ObjectId::null(), level, place }
}

#[test]
fn a_popup_rides_the_window_through_a_tween() {
    // Mid open-animation the window is at half scale while its buffer is unchanged:
    // the popup must halve with it, and stay on the same spot of the pane.
    let (translation, rotation, scale, root_size) = root();
    let (full, full_scale) = pose((0, 0), (200, 100), 1.0);
    let (half, half_scale) = popup_pose(
        translation,
        rotation,
        scale / 2.0,
        root_size,
        (200, 100),
        (0, 0),
        1.0,
    )
    .expect("committed");
    assert!((half.x - full.x / 2.0).abs() < 1e-5, "{half:?} vs {full:?}");
    assert!((half.y - full.y / 2.0).abs() < 1e-5, "{half:?} vs {full:?}");
    assert!((half_scale.x - full_scale.x / 2.0).abs() < 1e-5);
    assert!((half_scale.y - full_scale.y / 2.0).abs() < 1e-5);
}

#[test]
fn a_popup_turns_with_its_window() {
    // Yawed 90 degrees about Y, the pane's local +x becomes world -z, so an offset
    // that was to the left of the window is now behind it.
    let (translation, _, scale, root_size) = root();
    let rotation = Quaternion::from_angle_y(cgmath::Deg(90.0));
    let (posed, _) =
        popup_pose(translation, rotation, scale, root_size, (200, 100), (0, 0), 1.0)
            .expect("committed");
    assert!((posed.z - 0.3).abs() < 1e-5, "{posed:?}");
    assert!(posed.x.abs() < 0.1, "{posed:?}");
}

#[test]
fn a_popup_has_no_pose_before_either_side_has_committed() {
    let (translation, rotation, scale, _) = root();
    assert!(
        popup_pose(translation, rotation, scale, (0, 0), (200, 100), (0, 0), 1.0).is_none()
    );
    assert!(
        popup_pose(translation, rotation, scale, (800, 600), (0, 0), (0, 0), 1.0).is_none()
    );
}
