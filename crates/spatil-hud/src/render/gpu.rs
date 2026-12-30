/// Vulkan-only: zero-copy dmabuf import (`texture_from_dmabuf_fd`) exists only on the
/// wgpu Vulkan HAL.
pub fn vulkan_instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    })
}

pub async fn request_device(adapter: &wgpu::Adapter, required_features: wgpu::Features) -> (wgpu::Device, wgpu::Queue) {
    adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features,
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::default(),
            ..Default::default()
        })
        .await
        .unwrap()
}

/// A window's configured swapchain and the device behind it; the caller owns acquire/present.
pub struct WindowGpu {
    /// Kept for the surfaces of later windows on the same device.
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
}

pub async fn open_window(
    target: impl Into<wgpu::SurfaceTarget<'static>>,
    (width, height): (u32, u32),
    features: impl FnOnce(&wgpu::Adapter) -> wgpu::Features,
) -> WindowGpu {
    let instance = vulkan_instance();
    let surface = instance.create_surface(target).unwrap();

    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })
        .await
        .expect("no Vulkan adapter available -- hardware-accelerated dmabuf import requires Vulkan");

    let (device, queue) = request_device(&adapter, features(&adapter)).await;
    let config = configure_surface(&surface, &adapter, &device, (width, height));
    WindowGpu { instance, adapter, device, queue, surface, config }
}

/// Configures a window's surface for `device`: sRGB when offered, transparent when offered.
pub fn configure_surface(
    surface: &wgpu::Surface<'static>,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    (width, height): (u32, u32),
) -> wgpu::SurfaceConfiguration {
    let caps = surface.get_capabilities(adapter);
    let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
    if !format.is_srgb() {
        // Every blend (night light's multiply included) then runs on gamma-encoded values.
        tracing::warn!("no sRGB surface format; colours and night light will be off ({format:?})");
    }

    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width: width.max(1),
        height: height.max(1),
        present_mode: caps.present_modes[0],
        // A transparent mode when there is one, so a client (spatil-settings) can round its
        // corners; the compositor's own frames clear to an opaque void anyway.
        alpha_mode: [wgpu::CompositeAlphaMode::PreMultiplied, wgpu::CompositeAlphaMode::PostMultiplied]
            .into_iter()
            .find(|m| caps.alpha_modes.contains(m))
            .unwrap_or(caps.alpha_modes[0]),
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
    };
    surface.configure(device, &config);
    config
}

/// An adapter and device with no surface, for snapshots.
pub fn headless(
    features: impl FnOnce(&wgpu::Adapter) -> wgpu::Features,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let adapter = pollster::block_on(vulkan_instance().request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("no adapter: {e}"))?;
    let (device, queue) = pollster::block_on(request_device(&adapter, features(&adapter)));
    Ok((adapter, device, queue))
}

pub fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Depth Texture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    depth_texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// A colour-and-depth pass over the whole of `view`, both cleared.
pub fn begin_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    clear: [f32; 4],
) -> wgpu::RenderPass<'e> {
    let [r, g, b, a] = clear.map(f64::from);
    pass_onto(encoder, label, view, depth, wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }))
}

/// A pass over what `view` already shows.
pub fn begin_pass_over<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
) -> wgpu::RenderPass<'e> {
    pass_onto(encoder, label, view, depth, wgpu::LoadOp::Load)
}

fn pass_onto<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        occlusion_query_set: None,
        timestamp_writes: None,
        multiview_mask: None,
    })
}
