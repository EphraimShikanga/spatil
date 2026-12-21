use super::*;

fn apply(j: Jacobian, v: [f64; 2]) -> [f64; 2] {
    [j[0][0] * v[0] + j[0][1] * v[1], j[1][0] * v[0] + j[1][1] * v[1]]
}

fn rotation(deg: f64) -> Jacobian {
    let (s, c) = deg.to_radians().sin_cos();
    [[c, -s], [s, c]]
}

fn times(a: Jacobian, b: Jacobian) -> Jacobian {
    let mut m = [[0.0; 2]; 2];
    for (r, row) in m.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = a[r][0] * b[0][c] + a[r][1] * b[1][c];
        }
    }
    m
}

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

#[test]
fn a_window_that_faces_you_moves_as_the_screen_does() {
    for j in [[[1.0, 0.0], [0.0, 1.0]], [[2.0, 0.0], [0.0, 2.0]], rotation(30.0), times(rotation(-70.0), [[1.5, 0.0], [0.0, 1.5]])] {
        for d in [[1.0, 0.0], [0.0, 1.0], [3.0, -2.0]] {
            assert!(close(even_delta(j, d).unwrap(), d), "{j:?} {d:?}");
        }
    }
}

#[test]
fn a_reclined_window_moves_evenly_in_its_own_pixels() {
    // Seen at a slant: 4 surface pixels per screen pixel up the screen, 1 across it.
    for j in [[[1.0, 0.0], [0.0, 4.0]], times(rotation(30.0), [[1.0, 0.0], [0.0, 4.0]]), times(rotation(20.0), [[1.0, 0.7], [0.0, 3.0]])] {
        let s = (j[0][0] * j[1][1] - j[0][1] * j[1][0]).abs().sqrt();
        for deg in [0.0_f64, 45.0, 90.0, 135.0, 200.0] {
            let d = [deg.to_radians().cos(), deg.to_radians().sin()];
            let moved = apply(j, even_delta(j, d).unwrap());
            let speed = (moved[0] * moved[0] + moved[1] * moved[1]).sqrt();
            assert!((speed - s).abs() < 1e-9, "{j:?} at {deg}°: {speed} vs {s}");
        }
    }
}

#[test]
fn the_window_turns_the_motion_with_it() {
    // A window rolled 30° and squashed: right on the mouse is the window's own rotated right.
    let j = times(rotation(30.0), [[1.0, 0.0], [0.0, 4.0]]);
    let moved = apply(j, even_delta(j, [1.0, 0.0]).unwrap());
    let expected = apply(rotation(30.0), [2.0, 0.0]);
    assert!(close(moved, expected), "{moved:?} vs {expected:?}");
}

#[test]
fn an_edge_on_window_gives_no_correction() {
    assert_eq!(even_delta([[1.0, 0.0], [0.0, 0.0]], [1.0, 1.0]), None);
    assert_eq!(even_delta([[f64::NAN, 0.0], [0.0, 1.0]], [1.0, 1.0]), None);
}

#[test]
fn the_correction_fades_edge_on_and_at_the_edge() {
    assert_eq!(weight(0.0, 100.0), 1.0);
    assert_eq!(weight(FADE_FROM_DEG, 100.0), 1.0);
    assert_eq!(weight(FADE_TO_DEG, 100.0), 0.0);
    assert_eq!(weight(85.0, 100.0), 0.0);
    assert_eq!(weight(0.0, 0.0), 0.0);
    assert_eq!(weight(0.0, -3.0), 0.0);
    let mid = weight((FADE_FROM_DEG + FADE_TO_DEG) / 2.0, EDGE_PX / 2.0);
    assert!(mid > 0.0 && mid < 1.0);
}
