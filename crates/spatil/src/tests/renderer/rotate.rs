use super::*;

fn sample(transform: Transform, uv: (f32, f32)) -> (f32, f32) {
    let [a, b, c, d, ox, oy] = sample_matrix(transform);
    (a * uv.0 + b * uv.1 + ox, c * uv.0 + d * uv.1 + oy)
}

const ALL: [Transform; 8] = [
    Transform::Normal,
    Transform::_90,
    Transform::_180,
    Transform::_270,
    Transform::Flipped,
    Transform::Flipped90,
    Transform::Flipped180,
    Transform::Flipped270,
];

#[test]
fn every_transform_maps_the_screen_onto_the_whole_frame() {
    for t in ALL {
        let mut corners: Vec<(i32, i32)> = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .iter()
            .map(|&uv| {
                let (x, y) = sample(t, uv);
                (x.round() as i32, y.round() as i32)
            })
            .collect();
        corners.sort();
        assert_eq!(corners, vec![(0, 0), (0, 1), (1, 0), (1, 1)], "{t:?}");
    }
}

#[test]
fn a_quarter_turn_puts_the_frames_top_down_the_left_edge() {
    // The frame's top-left shows at the screen's bottom-left, its top-right at the top-left.
    assert_eq!(sample(Transform::_90, (0.0, 1.0)), (0.0, 0.0));
    assert_eq!(sample(Transform::_90, (0.0, 0.0)), (1.0, 0.0));
    assert_eq!(sample(Transform::_270, (1.0, 0.0)), (0.0, 0.0));
    assert_eq!(sample(Transform::_180, (1.0, 1.0)), (0.0, 0.0));
}

#[test]
fn ninety_and_two_seventy_undo_each_other() {
    for uv in [(0.25, 0.75), (0.1, 0.9), (0.6, 0.3)] {
        let there = sample(Transform::_90, uv);
        let back = sample(Transform::_270, there);
        assert!((back.0 - uv.0).abs() < 1e-6 && (back.1 - uv.1).abs() < 1e-6);
    }
}

#[test]
fn a_quarter_turn_swaps_the_sides() {
    assert_eq!(turned((1920, 1080), Transform::_90), (1080, 1920));
    assert_eq!(turned((1920, 1080), Transform::Flipped270), (1080, 1920));
    assert_eq!(turned((1920, 1080), Transform::_180), (1920, 1080));
    assert_eq!(turned(turned((800, 600), Transform::_270), Transform::_270), (800, 600));
}

#[test]
fn a_piece_maps_the_buffer_onto_only_that_piece() {
    let size = (200, 100);
    for t in ALL {
        let [a, b, c, d, ox, oy] = piece_matrix(t, [50, 20, 100, 40], size);
        let mut corners: Vec<(i32, i32)> = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .iter()
            .map(|&(u, v)| {
                let (x, y) = (a * u + b * v + ox, c * u + d * v + oy);
                ((x * 200.0).round() as i32, (y * 100.0).round() as i32)
            })
            .collect();
        corners.sort();
        assert_eq!(corners, vec![(50, 20), (50, 60), (150, 20), (150, 60)], "{t:?}");
    }
}
