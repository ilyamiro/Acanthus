use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use acanthus::app::{
    BuildId, PluginContainment, PluginLoader, PluginRegistrar, install_crash_handler,
};
use acanthus::core::{Color, PluginId, Signal, Vec2, enter_plugin};
use acanthus::image::{FillMode, MemorySlot};
use acanthus::render::{Gpu, Renderer, wgpu};
use acanthus::scene::{Fonts, Node, NodeId, Primitive, Scene};
use libloading::{Library, Symbol};

fn dylib_dir() -> PathBuf {
    std::env::current_exe()
        .expect("current exe")
        .parent()
        .expect("exe parent")
        .to_path_buf()
}

fn child_abort_mode(lib_path: &Path, report_dir: &Path) {
    let mut containment = PluginContainment::new();
    let pid = containment.register_plugin("panic-plugin");
    let blame = containment.blame_table();

    let ctx = install_crash_handler(report_dir.to_path_buf(), report_dir.join("crashes.json"));
    ctx.set_blamed_provider(move || blame.current_name());

    let lib = unsafe { Library::new(lib_path) }.expect("load panic-plugin");
    let abort_fn: Symbol<'_, extern "Rust" fn()> =
        unsafe { lib.get(b"panic_plugin_abort") }.expect("symbol panic_plugin_abort");
    let _enter = enter_plugin(pid);
    abort_fn();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--child-abort") {
        let lib_path = PathBuf::from(&args[2]);
        let report_dir = PathBuf::from(&args[3]);
        child_abort_mode(&lib_path, &report_dir);
        return;
    }

    let dir = dylib_dir();
    let example_so = dir.join("libexample_plugin.so");
    let panic_so = dir.join("libpanic_plugin.so");
    assert!(example_so.is_file(), "missing {}", example_so.display());
    assert!(panic_so.is_file(), "missing {}", panic_so.display());

    let host_id = BuildId::current();
    let mut loader = PluginLoader::new();
    let mut registrar = PluginRegistrar::new("example-plugin", ["Text".to_owned()]);
    loader
        .load_library(&example_so, &host_id, &mut registrar, false)
        .expect("load example-plugin");
    assert!(registrar.registered().contains("example-plugin.Badge"));
    assert!(registrar.registered().contains("example-plugin.Ticker"));

    let mut containment = PluginContainment::new();
    let example_pid = containment.register_plugin("example-plugin");
    let panic_pid = containment.register_plugin("panic-plugin");

    let example_lib = unsafe { Library::new(&example_so) }.expect("open example-plugin");
    let drive_signal: Symbol<'_, extern "Rust" fn(&Signal<i32>, i32) -> Option<PluginId>> =
        unsafe { example_lib.get(b"example_drive_signal") }.expect("symbol example_drive_signal");
    let build_badge: Symbol<'_, extern "Rust" fn(&mut Scene, NodeId, &str) -> NodeId> =
        unsafe { example_lib.get(b"example_build_badge") }.expect("symbol example_build_badge");

    let shared_counter = Signal::new(10i32);
    let seen_pid = containment
        .run_guarded(example_pid, || drive_signal(&shared_counter, 32))
        .expect("example plugin call succeeded");
    assert_eq!(shared_counter.get(), 42);
    assert_eq!(seen_pid, Some(example_pid));

    let mut scene = Scene::new(Fonts::new());
    let root = scene.root();
    let badge_id = containment
        .run_guarded(example_pid, || build_badge(&mut scene, root, "Plugin OK"))
        .expect("badge built");
    assert!(scene.get(badge_id).is_some());

    let create_tex: Symbol<'_, extern "Rust" fn(&wgpu::Device, &wgpu::Queue, [u8; 4]) -> wgpu::Texture> =
        unsafe { example_lib.get(b"example_create_texture") }.expect("symbol example_create_texture");
    if let Ok(gpu) = pollster::block_on(Gpu::new(Gpu::instance(), None)) {
        let plugin_rgba = [0u8, 200, 120, 255];
        let plugin_tex = containment
            .run_guarded(example_pid, || create_tex(&gpu.device, &gpu.queue, plugin_rgba))
            .expect("plugin texture created");
        let fonts = Fonts::new();
        let mut tex_scene = Scene::new(fonts.clone());
        tex_scene.set_viewport(Vec2::new(16.0, 16.0), 1.0);
        let slot = MemorySlot::new();
        let url = slot.set(2, 2, [255, 0, 0, 255].repeat(4));
        let tex_root = tex_scene.root();
        tex_scene.add(tex_root, Node::image(url).size(16.0, 16.0).fill_mode(FillMode::Stretch));
        let image_id = tex_scene
            .frame()
            .primitives
            .iter()
            .find_map(|p| match p {
                Primitive::Image(img) => Some(img.id),
                _ => None,
            })
            .expect("image primitive");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let ctx = gpu.context(format, tex_scene.images());
        ctx.set_external_texture(&gpu.device, image_id, 0, &plugin_tex);
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("plugin readback target"),
            size: wgpu::Extent3d { width: 16, height: 16, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut renderer = Renderer::with_context(&gpu.device, ctx, fonts);
        renderer.render(&gpu.device, &gpu.queue, &view, (16, 16), tex_scene.frame().primitives, Color::TRANSPARENT);
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("plugin readback"),
            size: 256 * 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(256), rows_per_image: Some(16) },
            },
            wgpu::Extent3d { width: 16, height: 16, depth_or_array_layers: 1 },
        );
        gpu.queue.submit(Some(encoder.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let px = [data[8 * 256 + 8 * 4], data[8 * 256 + 8 * 4 + 1], data[8 * 256 + 8 * 4 + 2], data[8 * 256 + 8 * 4 + 3]];
        assert_eq!(px, plugin_rgba, "plugin wgpu::Texture pixel mismatch across dylib boundary");
    }
    std::mem::forget(example_lib);

    let mut panic_reg = PluginRegistrar::new("panic-plugin", []);
    loader
        .load_library(&panic_so, &host_id, &mut panic_reg, false)
        .expect("load panic-plugin");

    let dropped_flag = Rc::new(Cell::new(false));
    let effect_signal = Signal::new(0i32);
    {
        let flag = dropped_flag.clone();
        let sig = effect_signal.clone();
        struct DropWatch(Rc<Cell<bool>>);
        impl Drop for DropWatch {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let watch = DropWatch(flag);
        containment.scope_mut(panic_pid).unwrap().effect(move || {
            let _ = (&watch, sig.get());
        });
    }

    let panic_lib = unsafe { Library::new(&panic_so) }.expect("open panic-plugin");
    let boom: Symbol<'_, extern "Rust" fn()> =
        unsafe { panic_lib.get(b"panic_plugin_boom") }.expect("symbol panic_plugin_boom");
    let outcome = containment.run_guarded(panic_pid, || boom());
    assert!(outcome.is_none(), "panic across dylib boundary must be caught");
    assert!(containment.is_quarantined("panic-plugin"));
    assert!(dropped_flag.get(), "quarantine must tear down the plugin scope");
    let events = containment.drain_events();
    assert_eq!(events.len(), 1);
    assert!(events[0].reason.contains("intentional plugin panic"));
    std::mem::forget(panic_lib);

    let tmp_dir = std::env::temp_dir().join(format!("acanthus-plugin-abort-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .arg("--child-abort")
        .arg(&panic_so)
        .arg(&tmp_dir)
        .status()
        .expect("spawn abort child");
    assert!(!status.success(), "aborted child must exit abnormally");
    let has_signal_report = std::fs::read_dir(&tmp_dir)
        .unwrap()
        .flatten()
        .any(|entry| {
            entry.file_name().to_string_lossy().starts_with("crash-signal-")
                && std::fs::read_to_string(entry.path())
                    .map(|body| body.contains("SIGABRT"))
                    .unwrap_or(false)
        });
    assert!(has_signal_report, "fatal signal handler must write SIGABRT report");
    let _ = std::fs::remove_dir_all(&tmp_dir);

    println!("ok    plugins (shared dylib load, signal/scene/wgpu::Texture bridge, caught unwind quarantine, abort verified)");
}
