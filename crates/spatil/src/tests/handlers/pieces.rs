use smithay::utils::{Buffer, Point};

use super::*;

fn plain(width: u32, height: u32) -> Fit {
    Fit { buffer: (width, height), scale: 1, transform: Transform::Normal, crop: None, size: None }
}

fn on_surface(x: i32, y: i32, w: i32, h: i32) -> Damage {
    Damage::Surface(Rectangle { loc: Point::from((x, y)), size: Size::from((w, h)) })
}

fn in_buffer(x: i32, y: i32, w: i32, h: i32) -> Damage {
    Damage::Buffer(Rectangle { loc: Point::<i32, Buffer>::from((x, y)), size: Size::from((w, h)) })
}

#[test]
fn a_change_is_its_own_piece() {
    assert_eq!(changed(&[on_surface(10, 20, 30, 40)], &plain(200, 100)), Some(vec![[10, 20, 30, 40]]));
    assert_eq!(changed(&[in_buffer(10, 20, 30, 40)], &plain(200, 100)), Some(vec![[10, 20, 30, 40]]));
}

#[test]
fn a_scaled_surface_counts_in_its_own_pixels_and_a_buffer_in_its() {
    let fit = Fit { scale: 2, ..plain(400, 200) };
    assert_eq!(changed(&[on_surface(10, 20, 30, 40)], &fit), Some(vec![[20, 40, 60, 80]]));
    assert_eq!(changed(&[in_buffer(10, 20, 30, 40)], &fit), Some(vec![[10, 20, 30, 40]]));
}

#[test]
fn a_viewport_rounds_outwards_and_takes_a_pixel_more() {
    // 300x150 shown as 200x100: one and a half pixels to each.
    let fit = Fit { size: Some((200, 100).into()), ..plain(300, 150) };
    assert_eq!(changed(&[on_surface(11, 3, 1, 1)], &fit), Some(vec![[15, 3, 4, 4]]));
    assert_eq!(changed(&[in_buffer(11, 3, 1, 1)], &fit), Some(vec![[11, 3, 1, 1]]));
    // A crop moves it.
    let fit = Fit { crop: Some(Rectangle::new((50.0, 20.0).into(), (100.0, 50.0).into())), size: Some((200, 100).into()), ..plain(300, 150) };
    assert_eq!(changed(&[on_surface(20, 20, 10, 10)], &fit), Some(vec![[59, 29, 7, 7]]));
}

#[test]
fn what_sticks_out_is_cut_off() {
    assert_eq!(changed(&[on_surface(-5, 90, 20, 30)], &plain(200, 100)), Some(vec![[0, 90, 15, 10]]));
    assert_eq!(changed(&[on_surface(190, 0, i32::MAX, 1)], &plain(200, 100)), Some(vec![[190, 0, 10, 1]]));
}

#[test]
fn whatever_is_unclear_is_all_of_it() {
    let fit = plain(200, 100);
    let whole = |damage: &[Damage], fit: &Fit| assert_eq!(changed(damage, fit), None, "{damage:?} {fit:?}");
    whole(&[], &fit);
    whole(&[on_surface(0, 0, i32::MAX, i32::MAX)], &fit);
    whole(&[on_surface(10, 10, 0, 5)], &fit);
    whole(&[on_surface(200, 10, 5, 5)], &fit);
    whole(&[on_surface(1, 1, 2, 2), in_buffer(500, 500, 5, 5)], &fit);
    let small = [on_surface(1, 1, 2, 2)];
    whole(&small, &Fit { transform: Transform::_90, ..fit });
    whole(&small, &Fit { transform: Transform::Flipped, ..fit });
    whole(&small, &Fit { scale: 0, ..fit });
    whole(&small, &Fit { scale: 3, ..fit });
    whole(&small, &Fit { size: Some((0, 10).into()), ..fit });
}

#[test]
fn many_pieces_become_the_one_round_them() {
    let many: Vec<Damage> = (0..40).map(|i| on_surface(i * 2, i, 1, 1)).collect();
    assert_eq!(changed(&many, &plain(200, 100)), Some(vec![[0, 0, 79, 40]]));
    // The same one again is one.
    let same: Vec<Damage> = (0..40).map(|_| on_surface(5, 5, 1, 1)).collect();
    assert_eq!(changed(&same, &plain(200, 100)), Some(vec![[5, 5, 1, 1]]));
}

#[test]
fn pieces_as_large_as_the_whole_are_the_whole() {
    assert_eq!(changed(&[on_surface(0, 0, 200, 60), on_surface(0, 40, 200, 60)], &plain(200, 100)), None);
}
