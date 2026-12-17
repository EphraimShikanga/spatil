use super::*;

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.06)
}

#[test]
fn capture_window_art_projects_where_chrome_measured_it() {
    // Capture.spec.json #15: a 52x34 span centred in a 70x46 box at (66, 129.5) with
    // `perspective: 160px`, turned `rotateY(-22deg)`.
    let parent = [66.0, 129.5];
    let p = M4::translate(parent[0], parent[1], 0.0).mul(&perspective(160.0, [35.0, 23.0]));
    let m = p.mul(&element([9.0, 6.0], M4::rotate_y(-22.0), [26.0, 17.0]));
    let got = bounds(&m.corners(52.0, 34.0));
    assert!(close(got, [78.28, 134.4, 48.39, 36.2]), "{got:?}");
}

#[test]
fn a_workbench_thumbnail_tilts_like_the_design() {
    // Windows.spec.json #16: the grid's `perspective: 520px` reaches only its children, and
    // the thumbnail is a grandchild without `preserve-3d`, so its `rotateY(14deg)` is flat.
    let m = element([16.0, 92.0], M4::rotate_y(14.0), [109.33 / 2.0, 68.33 / 2.0]);
    let got = bounds(&m.corners(109.33, 68.33));
    assert!(close(got, [17.62, 92.0, 106.08, 68.33]), "{got:?}");
}

#[test]
fn matrix3d_reads_columns() {
    let m = M4::matrix3d([1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.866025, 0.0, 0.0, -0.866025, 0.5, 0.0, 0.0, 0.0, 0.0, 1.0]);
    let r = M4::rotate_x(60.0);
    for i in 0..4 {
        for j in 0..4 {
            assert!((m.0[i][j] - r.0[i][j]).abs() < 1e-5, "{i},{j}");
        }
    }
}
