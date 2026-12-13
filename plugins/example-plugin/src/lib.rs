use acanthus::app::PluginRegistrar;
use acanthus::core::{Color, PluginId, Signal, current_plugin};
use acanthus::render::wgpu;
use acanthus::scene::{Anchors, Node, NodeId, Scene};

fn register(registrar: &mut PluginRegistrar) -> Result<(), String> {
    registrar.register("Badge").map_err(|e| e.to_string())?;
    registrar.register("Ticker").map_err(|e| e.to_string())?;
    registrar.register("ping").map_err(|e| e.to_string())?;
    Ok(())
}

acanthus::plugin!(register);

#[unsafe(no_mangle)]
pub extern "Rust" fn example_drive_signal(signal: &Signal<i32>, delta: i32) -> Option<PluginId> {
    signal.set(signal.get() + delta);
    current_plugin()
}

#[unsafe(no_mangle)]
pub extern "Rust" fn example_build_badge(scene: &mut Scene, parent: NodeId, label: &str) -> NodeId {
    let badge = scene.add(parent, Node::rect().size(96.0, 28.0).radius(8.0).color(Color::hex(0x89b4fa)));
    scene.add(badge, Node::text(label).color(Color::hex(0x11111b)).font_size(13.0).anchors(Anchors::center()));
    badge
}

#[unsafe(no_mangle)]
pub extern "Rust" fn example_create_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    rgba: [u8; 4],
) -> wgpu::Texture {
    let size = wgpu::Extent3d { width: 2, height: 2, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("example-plugin texture"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let pixels = rgba.repeat(4);
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &pixels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(8), rows_per_image: Some(2) },
        size,
    );
    texture
}
