use cgmath::Matrix4;
use smithay::reexports::wayland_server::backend::ObjectId;

use crate::renderer::pipeline::Vertex;

pub struct HudQuad {
    pub id: ObjectId,
    pub rect: [f32; 4],
}

pub struct TrayQuad {
    pub key: String,
    pub rect: [f32; 4],
    pub alpha: f32,
    /// Top-left, top-right, bottom-right, bottom-left on screen (logical px) when the texture
    /// lies in a CSS 3D plane rather than in `rect`.
    pub corners: Option<[[f32; 2]; 4]>,
}

/// The homography taking the unit square (u right, v down) to four screen corners.
pub fn square_to_quad(c: [[f32; 2]; 4]) -> [[f32; 3]; 3] {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = c;
    let (dx1, dy1) = (x1 - x2, y1 - y2);
    let (dx2, dy2) = (x3 - x2, y3 - y2);
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let det = dx1 * dy2 - dx2 * dy1;
    let (g, h) = if det.abs() < 1e-12 { (0.0, 0.0) } else { ((sx * dy2 - dx2 * sy) / det, (dx1 * sy - sx * dy1) / det) };
    [
        [x1 - x0 + g * x1, x3 - x0 + h * x3, x0],
        [y1 - y0 + g * y1, y3 - y0 + h * y3, y0],
        [g, h, 1.0],
    ]
}

/// A clip-space matrix for the unit HUD quad (±0.5, y up) drawn into four screen corners,
/// with `w` so the texture is sampled perspective-correctly.
#[rustfmt::skip]
pub fn projected_mvp(corners: [[f32; 2]; 4], screen_w: f32, screen_h: f32) -> Matrix4<f32> {
    let h = square_to_quad(corners);
    // (px, py) -> (u, v) = (px + 0.5, 0.5 - py); then screen (X, Y, W) = H·(u, v, 1);
    // clip = (2X/sw - W, W - 2Y/sh, 0, W).
    let row = |r: [f32; 3]| [r[0], -r[1], 0.5 * r[0] + 0.5 * r[1] + r[2]];
    let (x, y, w) = (row(h[0]), row(h[1]), row(h[2]));
    let cx = [2.0 * x[0] / screen_w - w[0], 2.0 * x[1] / screen_w - w[1], 2.0 * x[2] / screen_w - w[2]];
    let cy = [w[0] - 2.0 * y[0] / screen_h, w[1] - 2.0 * y[1] / screen_h, w[2] - 2.0 * y[2] / screen_h];
    // Column-major: columns multiply px, py, pz, 1.
    Matrix4::new(
        cx[0], cy[0], 0.0, w[0],
        cx[1], cy[1], 0.0, w[1],
        0.0,   0.0,   0.0, 0.0,
        cx[2], cy[2], 0.0, w[2],
    )
}

#[rustfmt::skip]
pub fn hud_mvp(rect: [f32; 4], screen_w: f32, screen_h: f32) -> Matrix4<f32> {
    let [x, y, w, h] = rect;
    let (cx, cy) = (x + w * 0.5, y + h * 0.5);
    Matrix4::new(
        2.0 * w / screen_w,          0.0,                         0.0, 0.0,
        0.0,                         2.0 * h / screen_h,          0.0, 0.0,
        0.0,                         0.0,                         0.0, 0.0,
        2.0 * cx / screen_w - 1.0,   1.0 - 2.0 * cy / screen_h,   0.0, 1.0,
    )
}

pub struct HudPipeline {
    pub pipeline: wgpu::RenderPipeline,
}

impl HudPipeline {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        quad_bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../../shaders/quad.wgsl"));

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hud pipeline layout"),
            bind_group_layouts: &[Some(quad_bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Vertex::layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self { pipeline }
    }
}

#[cfg(test)]
mod tests {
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
}
