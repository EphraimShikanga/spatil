//! `--hud-snapshot <dir>`: renders the HUD offscreen through the real pipelines and writes PNGs.

use std::path::{Path, PathBuf};

use crate::config::SpatilConfig;
use crate::renderer::WgpuState;

pub const WIDTH: u32 = 900;
pub const HEIGHT: u32 = 600;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

pub struct Snapshotter {
    width: u32,
    height: u32,
    target: wgpu::Texture,
    readback: Readback,
    out_dir: PathBuf,
}

/// A `MAP_READ` copy of a texture: rows padded to wgpu's copy alignment.
pub struct Readback {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub padded_row: u32,
    buffer: wgpu::Buffer,
}

impl Readback {
    pub fn new(device: &wgpu::Device, width: u32, height: u32, format: wgpu::TextureFormat) -> Self {
        let padded_row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self { width, height, format, padded_row, buffer }
    }

    pub fn copy_from(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 },
        );
    }

    pub fn map(&self, done: impl FnOnce(Result<(), wgpu::BufferAsyncError>) + Send + 'static) {
        self.buffer.slice(..).map_async(wgpu::MapMode::Read, done);
    }

    /// The mapped bytes, still padded; unmaps the buffer.
    pub fn take_padded(&self) -> Result<Vec<u8>, String> {
        let bytes = {
            let data = self.buffer.slice(..).get_mapped_range().map_err(|e| format!("map: {e:?}"))?;
            data.to_vec()
        };
        self.buffer.unmap();
        Ok(bytes)
    }
}

/// Padded 8-bit BGRA or RGBA rows as tight, opaque RGBA.
pub fn rgba_rows(padded: &[u8], width: u32, padded_row: u32, format: wgpu::TextureFormat) -> Result<Vec<u8>, String> {
    use wgpu::TextureFormat as F;
    let bgra = match format {
        F::Bgra8Unorm | F::Bgra8UnormSrgb => true,
        F::Rgba8Unorm | F::Rgba8UnormSrgb => false,
        other => return Err(format!("cannot read back {other:?}")),
    };
    let mut rgba = Vec::with_capacity(padded.len() / padded_row.max(1) as usize * width as usize * 4);
    for row in padded.chunks(padded_row as usize) {
        for px in row[..(width * 4) as usize].chunks(4) {
            if bgra {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            } else {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
    }
    Ok(rgba)
}

pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(rgba))
        .map_err(|e| e.to_string())
}

/// A renderer with no surface, sized for snapshots; the DRM path builds the same way.
pub fn headless(config: &SpatilConfig) -> Result<WgpuState, String> {
    headless_sized(config, WIDTH, HEIGHT)
}

pub fn headless_sized(config: &SpatilConfig, width: u32, height: u32) -> Result<WgpuState, String> {
        let instance = crate::renderer::new_vulkan_instance();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no adapter: {e}"))?;
        let (device, queue) = pollster::block_on(crate::renderer::request_device(&adapter));

        Ok(WgpuState::from_device(device, queue, &adapter, FORMAT, width, height, config))
}

impl Snapshotter {
    pub fn new(wgpu: &WgpuState, out_dir: &Path) -> Result<Self, String> {
        Self::sized(wgpu, out_dir, WIDTH, HEIGHT)
    }

    pub fn sized(wgpu: &WgpuState, out_dir: &Path, width: u32, height: u32) -> Result<Self, String> {
        let target = wgpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hud snapshot target"),
            size: wgpu::Extent3d { width: width, height: height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let readback = Readback::new(&wgpu.device, width, height, FORMAT);
        std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
        Ok(Self { width, height, target, readback, out_dir: out_dir.to_path_buf() })
    }

    pub fn capture(
        &self,
        gpu: &mut WgpuState,
        world: &mut hecs::World,
        name: &str,
    ) -> Result<PathBuf, String> {
        let view = self.target.create_view(&wgpu::TextureViewDescriptor::default());
        // Snapshots are compared with the design: never tinted, whatever the config says.
        let night_light = std::mem::replace(&mut gpu.night_light, [1.0; 3]);
        gpu.render(world, &view);
        gpu.night_light = night_light;

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("hud snapshot copy") });
        self.readback.copy_from(&mut encoder, &self.target);
        gpu.queue.submit(std::iter::once(encoder.finish()));

        self.readback.map(|_| {});
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("poll: {e}"))?;
        let padded = self.readback.take_padded()?;
        let rgba = rgba_rows(&padded, self.width, self.readback.padded_row, FORMAT)?;

        let path = self.out_dir.join(format!("{name}.png"));
        write_png(&path, self.width, self.height, &rgba)?;
        Ok(path)
    }
}
