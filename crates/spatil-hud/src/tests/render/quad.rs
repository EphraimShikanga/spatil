#[test]
fn the_square_lands_on_its_four_corners() {
    let c = [[10.0, 20.0], [110.0, 30.0], [95.0, 90.0], [15.0, 80.0]];
    let h = square_to_quad(c);
    for (i, (u, v)) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].into_iter().enumerate() {
        let w = h[2][0] * u + h[2][1] * v + h[2][2];
        let x = (h[0][0] * u + h[0][1] * v + h[0][2]) / w;
        let y = (h[1][0] * u + h[1][1] * v + h[1][2]) / w;
        assert!((x - c[i][0]).abs() < 1e-3 && (y - c[i][1]).abs() < 1e-3, "corner {i}: {x},{y}");
    }
    // And through the clip-space matrix: the unit quad's top-left (-0.5, +0.5) → corner 0.
    let m = projected_mvp(c, 200.0, 100.0);
    let p = m * cgmath::Vector4::new(-0.5, 0.5, 0.0, 1.0);
    let (sx, sy) = ((p.x / p.w + 1.0) * 100.0, (1.0 - p.y / p.w) * 50.0);
    assert!((sx - 10.0).abs() < 1e-3 && (sy - 20.0).abs() < 1e-3, "{sx},{sy}");
}

use super::*;
use cgmath::{SquareMatrix, Vector4};

fn project(mvp: Matrix4<f32>, local: [f32; 2]) -> (f32, f32) {
    let p = mvp * Vector4::new(local[0], local[1], 0.0, 1.0);
    (p.x, p.y)
}

#[test]
fn a_full_screen_rect_fills_clip_space() {
    let mvp = hud_mvp([0.0, 0.0, 1920.0, 1080.0], 1920.0, 1080.0);
    let (x, y) = project(mvp, [-0.5, 0.5]);
    assert!((x + 1.0).abs() < 1e-5 && (y - 1.0).abs() < 1e-5, "{x} {y}");
    let (x, y) = project(mvp, [0.5, -0.5]);
    assert!((x - 1.0).abs() < 1e-5 && (y + 1.0).abs() < 1e-5, "{x} {y}");
}

#[test]
fn a_top_anchored_bar_lands_at_the_top_of_the_screen() {
    let mvp = hud_mvp([0.0, 0.0, 1920.0, 40.0], 1920.0, 1080.0);
    let (_, top) = project(mvp, [0.0, 0.5]);
    let (_, bottom) = project(mvp, [0.0, -0.5]);
    assert!((top - 1.0).abs() < 1e-5, "top {top}");
    assert!((bottom - (1.0 - 2.0 * 40.0 / 1080.0)).abs() < 1e-5, "bottom {bottom}");
    assert!(bottom < top, "screen Y must grow downward");
}

#[test]
fn a_corner_rect_stays_in_its_corner() {
    let (sw, sh) = (800.0, 600.0);
    let mvp = hud_mvp([sw - 64.0, sh - 64.0, 48.0, 48.0], sw, sh);
    let (right, bottom) = project(mvp, [0.5, -0.5]);
    assert!((right - (1.0 - 2.0 * 16.0 / sw)).abs() < 1e-5, "right {right}");
    assert!((bottom - (-1.0 + 2.0 * 16.0 / sh)).abs() < 1e-5, "bottom {bottom}");
}

#[test]
fn the_projection_is_pure_translation_and_scale() {
    let mvp = hud_mvp([100.0, 50.0, 200.0, 80.0], 1280.0, 720.0);
    assert_eq!(mvp.x.y, 0.0);
    assert_eq!(mvp.y.x, 0.0);
    assert!(mvp.determinant().abs() < 1e-9, "z column is intentionally flat");
}
