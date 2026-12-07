# Rendering

`acanthus-render` turns display lists produced by `acanthus-scene` into GPU frames using `wgpu` on Vulkan. It is decoupled from Wayland so the exact same renderer drives live Wayland surfaces and offscreen headless verification (`acanthus_app::testing::Headless`).

## Shared `GpuContext` and per-surface renderers

A process opens a single `Gpu` (Vulkan adapter, device, and queue) and shares one `GpuContext` per swapchain texture format across all Wayland surfaces. Adapter selection is explicit through power preference options rather than assuming a single GPU, supporting hybrid-GPU laptops predictably.

Each Wayland surface (or headless target) owns a lightweight per-surface renderer referencing the shared `GpuContext`, reusing instance and vertex buffer capacities across frames so steady-state rendering performs zero per-frame heap allocations.

## Primitives and pipelines

Display lists contain flat streams of typed primitives:

1. **SDF rounded quads (`Primitive::Quad`).** Instanced signed-distance-field rectangles supporting solid fills, linear gradients, uniform or per-corner radii, anti-aliased borders, affine transforms, and rounded shape clipping.
2. **Glyphs (`Primitive::Glyph`).** Rasterised with `swash` into an LRU atlas split into compact single-channel `R8` pages for monochrome text masks and `RGBA` pages only for colour glyphs (emoji). Scaled text quantises rasterisation to quarter octaves between 0.25x and 4x so scale animations stay crisp without thrashing the atlas.
3. **Images (`Primitive::Image`).** Uploaded from `acanthus-image::ImageStore` (raster, laid-out SVG, animated frames, `MemorySlot` canvas/video/screencopy). Supports optional CPU box-filter mipmap chains (`Node::mipmap(true)`) sampled with hardware gradients and reference-counted eviction when unused.
4. **Offscreen layers (`Primitive::LayerBegin` / `LayerEnd`).** Group opacity (`layer.enabled`), nested rounded/rotated clip stacks (automatically allocated only when an inner rounded or rotated clip nests inside an outer shape clip), and `LayerEffect` passes:
   - Separable Gaussian blur with a hash-keyed texture cache.
   - Drop shadow (`LayerEffect::shadow`).
   - Alpha mask (`LayerEffect::mask`).
   - Colour adjustment (`LayerEffect::adjust`).
   Layer textures are freed as soon as their owning node becomes invisible.

## Built-in and application shader effects

`acanthus-render` ships 19 built-in WGSL `ShaderEffect`s (`GridPattern`, `DashedEllipse`, `Vignette`, `CornerCutout`, `RoundedMask`, `MarqueeScroll`, `WallpaperBlend`, `WidgetOutline`, `SeekbarWave`, `CurtainWipe`, `ScreenWipe`, `FluidWave`, `CircularWaveGauge`, `CircularWaveGaugeSmooth`, `VisualizerBars`, `VisualizerWave`, `VisualizerRingWave`, `Ghost`, and `BorderCharge`).

Applications can add domain-specific WGSL effects without modifying the engine by calling `acanthus_scene::register_app_effects(&[AppEffect { label, wgsl }])` once before the first frame, then referencing them as `ShaderEffect::App(index)`. The renderer automatically prepends `effect_base.wgsl` (common vertex stage, uniforms, parameter slots, optional two source textures, and `ShaderData` storage buffer) before compiling each effect body.

## Present policy and opaque regions

wgpu 30 presents through Vulkan WSI without incremental surface damage (`VK_KHR_incremental_present`), so `acanthus-wayland` uses `PresentPolicy::FullCommit` while publishing exact opaque rectangles from `Scene::opaque_rects` via `wl_surface::set_opaque_region`. Keeping opaque regions accurate lets the Wayland compositor skip blending behind solid bars, cards, and wallpapers.

## Device-lost and surface-lost recovery

`Gpu::is_lost()` tracks Vulkan device-loss notifications without panicking. When a device loss occurs, `acanthus-wayland` reopens the device and recreates every surface renderer automatically (images re-upload from `ImageStore` and glyphs re-rasterise transparently). On `CurrentSurfaceTexture::Lost`, only the affected swapchain is rebuilt.

## Headless verification

`acanthus_app::testing::Headless::new(width, height, scale)` renders any `Scene` offscreen through the real `acanthus-render` pipeline (working on software Vulkan such as Mesa lavapipe in CI) with scripted pointer/key replay and stall injection (`Script`), saving PNGs and JSON frame logs. Tests skip cleanly with `NoAdapter` when no Vulkan adapter is installed.
