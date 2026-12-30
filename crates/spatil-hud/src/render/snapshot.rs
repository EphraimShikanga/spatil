//! Offscreen frames read back from the GPU and written as PNGs.

use std::path::{Path, PathBuf};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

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
        self.copy_piece(encoder, texture, (0, 0));
    }

    /// Copies the piece of `texture` whose top left corner is `at`, as large as this is.
    pub fn copy_piece(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, at: (u32, u32)) {
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x: at.0, y: at.1, z: 0 },
                ..texture.as_image_copy()
            },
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
        self.with_padded(<[u8]>::to_vec)
    }

    /// `read` sees the mapped bytes, still padded; unmaps the buffer.
    pub fn with_padded<T>(&self, read: impl FnOnce(&[u8]) -> T) -> Result<T, String> {
        let result = {
            let data = self.buffer.slice(..).get_mapped_range().map_err(|e| format!("map: {e:?}"))?;
            read(&data)
        };
        self.buffer.unmap();
        Ok(result)
    }
}

/// Padded 8-bit BGRA or RGBA rows as tight, opaque RGBA.
pub fn rgba_rows(padded: &[u8], width: u32, padded_row: u32, format: wgpu::TextureFormat) -> Result<Vec<u8>, String> {
    let mut rgba = tight_rows(padded, width, padded_row, format)?;
    rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|px| px[3] = 255);
    Ok(rgba)
}

/// The same with its transparency. Apps multiply their colours by it as they are written, not in
/// linear light, and PNG wants them back.
pub fn see_through_rows(padded: &[u8], width: u32, padded_row: u32, format: wgpu::TextureFormat) -> Result<Vec<u8>, String> {
    let mut rgba = tight_rows(padded, width, padded_row, format)?;
    for px in rgba.as_chunks_mut::<4>().0.iter_mut().filter(|px| px[3] != 255) {
        let alpha = u32::from(px[3]);
        for v in &mut px[..3] {
            *v = (u32::from(*v) * 255 + alpha / 2).checked_div(alpha).unwrap_or(0).min(255) as u8;
        }
    }
    Ok(rgba)
}

fn tight_rows(padded: &[u8], width: u32, padded_row: u32, format: wgpu::TextureFormat) -> Result<Vec<u8>, String> {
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
                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            } else {
                rgba.extend_from_slice(px);
            }
        }
    }
    Ok(rgba)
}

pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    encode_png(std::io::BufWriter::new(file), width, height, rgba)
}

pub fn encode_png(to: impl std::io::Write, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let mut encoder = png::Encoder::new(to, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(rgba))
        .map_err(|e| e.to_string())
}

impl Snapshotter {
    pub fn new(device: &wgpu::Device, out_dir: &Path, width: u32, height: u32) -> Result<Self, String> {
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hud snapshot target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let readback = Readback::new(device, width, height, FORMAT);
        std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
        Ok(Self { width, height, target, readback, out_dir: out_dir.to_path_buf() })
    }

    /// Has `render` draw into the target, then writes it as `<name>.png`.
    pub fn capture(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        render: impl FnOnce(&wgpu::TextureView),
    ) -> Result<PathBuf, String> {
        let view = self.target.create_view(&wgpu::TextureViewDescriptor::default());
        render(&view);

        let mut encoder = device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("hud snapshot copy") });
        self.readback.copy_from(&mut encoder, &self.target);
        queue.submit(std::iter::once(encoder.finish()));

        self.readback.map(|_| {});
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("poll: {e}"))?;
        let padded = self.readback.take_padded()?;
        let rgba = rgba_rows(&padded, self.width, self.readback.padded_row, FORMAT)?;

        let path = self.out_dir.join(format!("{name}.png"));
        write_png(&path, self.width, self.height, &rgba)?;
        Ok(path)
    }
}

#[cfg(test)]
#[path = "../tests/render/snapshot.rs"]
mod tests;
