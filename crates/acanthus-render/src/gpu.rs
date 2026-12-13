use std::cell::RefCell;
use std::os::unix::io::OwnedFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use acanthus_scene::ImageStore;

use crate::renderer::GpuContext;

/// Single-plane Linux DMA-buf image descriptor for zero-copy texture import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmabufDesc {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Texture format matching the DMA-buf pixel layout.
    pub format: wgpu::TextureFormat,
    /// DRM format modifier (for example `0` for linear layout).
    pub drm_modifier: u64,
    /// Row stride in bytes.
    pub stride: u64,
    /// Plane byte offset within the DMA-buf.
    pub offset: u64,
}

/// Why a Linux DMA-buf could not be imported into the GPU device.
#[derive(Debug, thiserror::Error)]
pub enum DmabufError {
    /// The active GPU backend or driver does not expose `VK_EXT_external_memory_dma_buf` and `VK_EXT_image_drm_format_modifier`.
    #[error("DMA-buf import is not supported by the active GPU device")]
    Unsupported,
    /// The descriptor has zero dimensions or a zero row stride.
    #[error("invalid DMA-buf dimensions or stride")]
    InvalidDimensions,
    /// The Vulkan driver rejected the DMA-buf image or memory import.
    #[error("DMA-buf import failed: {0}")]
    Import(String),
}

/// Why the GPU could not be set up.
#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    /// No adapter satisfies the request.
    #[error("no compatible GPU adapter: {0}")]
    Adapter(#[from] wgpu::RequestAdapterError),
    /// The device could not be opened.
    #[error("failed to open GPU device: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    /// The window surface could not be created.
    #[error("failed to create surface: {0}")]
    Surface(#[from] wgpu::CreateSurfaceError),
}

/// The GPU connection of a process: instance, adapter, device and queue, plus the render contexts shared between renderers.
pub struct Gpu {
    /// The wgpu instance.
    pub instance: wgpu::Instance,
    /// The selected adapter.
    pub adapter: wgpu::Adapter,
    /// The opened device.
    pub device: wgpu::Device,
    /// The command queue.
    pub queue: wgpu::Queue,
    contexts: RefCell<Vec<GpuContext>>,
    lost: Arc<AtomicBool>,
}

impl Gpu {
    /// Creates an instance on Vulkan, or on the backends named by `WGPU_BACKEND`.
    pub fn instance() -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        if std::env::var_os("WGPU_BACKEND").is_none() {
            desc.backends = wgpu::Backends::VULKAN;
        }
        wgpu::Instance::new(desc)
    }

    /// Picks a low-power adapter compatible with `surface` when one is given and opens a device on it.
    ///
    /// Once the device is lost, [`Gpu::is_lost`] turns true and GPU errors are logged instead of panicking.
    pub async fn new(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<Self, GpuError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: surface,
                ..Default::default()
            })
            .await?;
        let info = adapter.get_info();
        tracing::info!(name = %info.name, backend = ?info.backend, "selected GPU adapter");
        let mut required_features = wgpu::Features::empty();
        if adapter.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF) {
            required_features |= wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("acanthus device"),
                required_features,
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await?;
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |reason, message| {
            flag.store(true, Ordering::Release);
            if reason == wgpu::DeviceLostReason::Unknown {
                tracing::warn!(%message, "GPU device lost");
            }
        });
        let flag = lost.clone();
        device.on_uncaptured_error(Arc::new(move |error| {
            if flag.load(Ordering::Acquire) {
                tracing::debug!(%error, "GPU error after device loss");
            } else {
                panic!("wgpu error: {error}");
            }
        }));
        Ok(Gpu { instance, adapter, device, queue, contexts: RefCell::new(Vec::new()), lost })
    }

    /// True once the device is lost (driver reset, GPU removed, [`wgpu::Device::destroy`]); the owner then opens a new [`Gpu`] and rebuilds its renderers and surfaces.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// True when the opened Vulkan device enabled `VK_EXT_external_memory_dma_buf` and `VK_EXT_image_drm_format_modifier` for zero-copy texture import.
    pub fn supports_dmabuf(&self) -> bool {
        self.device.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
    }

    /// Imports a single-plane Linux DMA-buf file descriptor as a sampled [`wgpu::Texture`] through `wgpu-hal` without copying pixels through CPU memory.
    ///
    /// # Safety
    ///
    /// `fd` must be a valid Linux DMA-buf whose backing memory matches `desc` (`width`, `height`, `format`, `drm_modifier`, `stride`, and `offset`) and is ready to be sampled by Vulkan.
    pub unsafe fn import_dmabuf(&self, fd: OwnedFd, desc: &DmabufDesc) -> Result<wgpu::Texture, DmabufError> {
        if desc.width == 0 || desc.height == 0 || desc.stride == 0 {
            return Err(DmabufError::InvalidDimensions);
        }
        if !self.supports_dmabuf() {
            return Err(DmabufError::Unsupported);
        }
        let size = wgpu::Extent3d { width: desc.width, height: desc.height, depth_or_array_layers: 1 };
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("acanthus dmabuf"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: desc.format,
            usage: wgpu::wgt::TextureUses::RESOURCE,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: Vec::new(),
        };
        let hal_texture = {
            let hal_device =
                unsafe { self.device.as_hal::<wgpu::hal::api::Vulkan>() }.ok_or(DmabufError::Unsupported)?;
            unsafe { hal_device.texture_from_dmabuf_fd(fd, &hal_desc, desc.drm_modifier, desc.stride, desc.offset) }
                .map_err(|e| DmabufError::Import(e.to_string()))?
        };
        let wgpu_desc = wgpu::TextureDescriptor {
            label: Some("acanthus dmabuf"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: desc.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        Ok(unsafe {
            self.device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                hal_texture,
                &wgpu_desc,
                wgpu::wgt::TextureUses::RESOURCE,
            )
        })
    }

    /// The shared render context for `format` and `images`, created on first use and reused by later renderers.
    pub fn context(&self, format: wgpu::TextureFormat, images: &ImageStore) -> GpuContext {
        let mut contexts = self.contexts.borrow_mut();
        if let Some(found) = contexts.iter().find(|c| c.matches(format, images)) {
            return found.clone();
        }
        let context = GpuContext::new(&self.device, format, images.clone());
        contexts.push(context.clone());
        context
    }

    /// A surface configuration of the given size, preferring an 8-bit RGBA or BGRA format and premultiplied alpha when the compositor supports it.
    pub fn surface_config(&self, surface: &wgpu::Surface<'_>, width: u32, height: u32) -> wgpu::SurfaceConfiguration {
        let caps = surface.get_capabilities(&self.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .unwrap_or(caps.formats[0]);
        let alpha_mode = [wgpu::CompositeAlphaMode::PreMultiplied, wgpu::CompositeAlphaMode::Auto]
            .into_iter()
            .find(|m| caps.alpha_modes.contains(m))
            .unwrap_or(caps.alpha_modes[0]);
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        };
        wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        }
    }
}
