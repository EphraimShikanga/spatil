//! CSS 3D transforms as Chrome composes them, down to the four screen corners of an element.

/// A 4x4 matrix, row-major, acting on column vectors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct M4(pub [[f64; 4]; 4]);

impl M4 {
    pub const IDENTITY: M4 = M4([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);

    pub fn mul(&self, o: &M4) -> M4 {
        let mut r = [[0.0; 4]; 4];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = (0..4).map(|k| self.0[i][k] * o.0[k][j]).sum();
            }
        }
        M4(r)
    }

    pub fn translate(x: f64, y: f64, z: f64) -> M4 {
        let mut m = Self::IDENTITY;
        m.0[0][3] = x;
        m.0[1][3] = y;
        m.0[2][3] = z;
        m
    }

    pub fn scale(s: f64) -> M4 {
        let mut m = Self::IDENTITY;
        m.0[0][0] = s;
        m.0[1][1] = s;
        m
    }

    /// `rotateX(deg)`: screen y grows down, so positive tips the top away.
    pub fn rotate_x(deg: f64) -> M4 {
        let (s, c) = deg.to_radians().sin_cos();
        M4([[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0], [0.0, 0.0, 0.0, 1.0]])
    }

    pub fn rotate_y(deg: f64) -> M4 {
        let (s, c) = deg.to_radians().sin_cos();
        M4([[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0], [0.0, 0.0, 0.0, 1.0]])
    }

    /// `rotate(deg)` / `rotateZ(deg)`.
    pub fn rotate_z(deg: f64) -> M4 {
        let (s, c) = deg.to_radians().sin_cos();
        M4([[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]])
    }

    /// `perspective(d)`.
    pub fn perspective(d: f64) -> M4 {
        let mut m = Self::IDENTITY;
        m.0[3][2] = -1.0 / d;
        m
    }

    /// CSS `matrix3d(a1, b1, c1, d1, a2, …)`: sixteen values in column order.
    pub fn matrix3d(v: [f64; 16]) -> M4 {
        let mut m = [[0.0; 4]; 4];
        for (col, chunk) in v.chunks(4).enumerate() {
            for (row, x) in chunk.iter().enumerate() {
                m[row][col] = *x;
            }
        }
        M4(m)
    }

    /// Projects a point of the z = 0 plane.
    pub fn project(&self, x: f64, y: f64) -> [f64; 2] {
        let m = &self.0;
        let w = m[3][0] * x + m[3][1] * y + m[3][3];
        [(m[0][0] * x + m[0][1] * y + m[0][3]) / w, (m[1][0] * x + m[1][1] * y + m[1][3]) / w]
    }

    /// The homography of the z = 0 plane: element-local px to screen px.
    pub fn plane(&self) -> [[f32; 3]; 3] {
        let m = &self.0;
        [
            [m[0][0] as f32, m[0][1] as f32, m[0][3] as f32],
            [m[1][0] as f32, m[1][1] as f32, m[1][3] as f32],
            [m[3][0] as f32, m[3][1] as f32, m[3][3] as f32],
        ]
    }

    /// The corners (TL, TR, BR, BL) of a `w`x`h` element.
    pub fn corners(&self, w: f64, h: f64) -> [[f32; 2]; 4] {
        [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| {
            let p = self.project(x, y);
            [p[0] as f32, p[1] as f32]
        })
    }
}

/// An element at `at` in its parent with `transform` about `origin` (element-local px):
/// local px to parent px, `translate(at + origin) · T · translate(-origin)`.
pub fn element(at: [f64; 2], transform: M4, origin: [f64; 2]) -> M4 {
    M4::translate(at[0] + origin[0], at[1] + origin[1], 0.0)
        .mul(&transform)
        .mul(&M4::translate(-origin[0], -origin[1], 0.0))
}

/// A parent's `perspective: d` with `perspective-origin` at `origin` (parent px), applied to
/// what its children's transforms produce: `translate(O) · perspective(d) · translate(-O)`.
pub fn perspective(d: f64, origin: [f64; 2]) -> M4 {
    M4::translate(origin[0], origin[1], 0.0)
        .mul(&M4::perspective(d))
        .mul(&M4::translate(-origin[0], -origin[1], 0.0))
}

/// Axis-aligned bounds of corners, as `getBoundingClientRect` reports a transformed box.
pub fn bounds(c: &[[f32; 2]; 4]) -> [f32; 4] {
    crate::shell::canvas::bounds(c)
}

#[cfg(test)]
mod tests {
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
}
