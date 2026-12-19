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
