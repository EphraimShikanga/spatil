//! The eye the world is seen from, and the lens each screen sees it through.

use cgmath::{Deg, Matrix4, Point3, Vector3};

/// cgmath/OpenGL produce clip-space depth in [-1, 1]; wgpu expects [0, 1].
#[rustfmt::skip]
pub const OPENGL_TO_WGPU_MATRIX: Matrix4<f32> = Matrix4::new(
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 0.5, 0.0,
    0.0, 0.0, 0.5, 1.0,
);

#[derive(Clone, Copy)]
pub struct Camera {
    pub eye: Point3<f32>,
    pub target: Point3<f32>,
    pub up: Vector3<f32>,
    pub aspect: f32,
    pub fovy: f32,
    pub znear: f32,
    pub zfar: f32,
    /// An off-axis window onto the view: left, right, bottom, top on the plane one unit
    /// ahead. `None` is the symmetric frustum of `fovy` and `aspect`.
    pub lens: Option<[f32; 4]>,
}

/// The lens of a screen at `rect` (x, y, w, h in logical pixels, y down) when the screen at
/// `primary` has the symmetric frustum of `fovy`: the same eye, the same image plane, the
/// same angle per logical pixel.
pub fn lens_for(fovy: f32, primary: [f32; 4], rect: [f32; 4]) -> [f32; 4] {
    let t = (fovy.to_radians() / 2.0).tan();
    let r = t * primary[2] / primary[3].max(1.0);
    let k = 2.0 * t / primary[3].max(1.0);
    let left = -r + (rect[0] - primary[0]) * k;
    let top = t - (rect[1] - primary[1]) * k;
    [left, left + rect[2] * k, top - rect[3] * k, top]
}

impl Camera {
    pub fn new(aspect: f32) -> Self {
        Self {
            eye: Point3::new(0.0, 0.0, 3.0),
            target: Point3::new(0.0, 0.0, 0.0),
            up: Vector3::unit_y(),
            aspect,
            fovy: 45.0,
            znear: 0.1,
            zfar: 100.0,
            lens: None,
        }
    }

    pub fn set_aspect(&mut self, aspect: f32) {
        self.aspect = aspect;
    }

    pub fn build_view_matrix(&self) -> Matrix4<f32> {
        Matrix4::look_at_rh(self.eye, self.target, self.up)
    }

    pub fn build_view_projection_matrix(&self) -> Matrix4<f32> {
        OPENGL_TO_WGPU_MATRIX * self.projection() * self.build_view_matrix()
    }

    pub fn projection(&self) -> Matrix4<f32> {
        match self.lens {
            None => cgmath::perspective(Deg(self.fovy), self.aspect, self.znear, self.zfar),
            Some([l, r, b, t]) => {
                let n = self.znear;
                cgmath::frustum(l * n, r * n, b * n, t * n, n, self.zfar)
            }
        }
    }

    pub fn forward(&self) -> Vector3<f32> {
        use cgmath::InnerSpace;
        (self.target - self.eye).normalize()
    }

    pub fn screen_axes(&self) -> (Vector3<f32>, Vector3<f32>) {
        use cgmath::InnerSpace;
        let forward = self.forward();
        let right = forward.cross(self.up).normalize();
        (right, right.cross(forward))
    }

    pub fn build_inverse_view_projection_matrix(&self) -> Option<Matrix4<f32>> {
        use cgmath::SquareMatrix;
        self.build_view_projection_matrix().invert()
    }
}
