# Scene and layout

`acanthus-scene` owns the retained node tree, layout solver, text shaping, input routing, virtualised lists, canvas/video hosts, and display-list generation. It has no GPU or Wayland dependency, so every view can be built and verified in fast unit tests.

## Scene and node arena

Nodes live in a `SlotMap` arena owned by `Scene` and addressed by `NodeId`:

```rust
use acanthus_core::{Color, Vec2};
use acanthus_scene::{Anchors, Fonts, Node, Scene};

let mut scene = Scene::new(Fonts::new());
scene.set_viewport(Vec2::new(640.0, 480.0), 1.0);
let root = scene.root();

let card = scene.add(
    root,
    Node::rect()
        .size(280.0, 120.0)
        .radius(12.0)
        .color(Color::hex(0x1e1e2e))
        .border(1.0, Color::hex(0x45475a))
        .anchors(Anchors::center()),
);
scene.add(card, Node::text("Ready").font_size(15.0).color(Color::hex(0xcdd6f4)).anchors(Anchors::center()));
let frame = scene.frame();
assert!(frame.changed);
```

### Node kinds

- `Node::item()` — invisible container / layout group.
- `Node::rect()` — filled rectangle with solid colour or linear `Gradient`, uniform `radius` or per-corner `radii`, and `border(width, color)`.
- `Node::text(...)` / `Node::styled(...)` — plain or Qt `StyledText` subset (`<b>`, `<i>`, `<u>`, `<p>`, `<h1>`–`<h6>`, `<ul>`/`<ol>`/`<li>`, `<a href>` with `Node::on_link` and `Scene::link_at`).
- `Node::image(source)` — raster, SVG (re-rendered at laid-out size), animated GIF/WebP (`.animated(true)`), `FillMode` (`Stretch`, `PreserveAspectFit`, `PreserveAspectCrop`, `Tile`, `Pad`), optional `.mipmap(true)`.
- `Node::canvas(paint)` — custom 2D vector drawing via `acanthus_image::{Painting, Path}` rasterised at device scale into a `MemorySlot`; automatically repaints when resized or when any signal read inside `paint` changes.
- `Node::shader(effect, params)` — GPU `ShaderEffect` with optional `.shader_sources([from, to])` and `.shader_data(ShaderData)`.
- `Scene::video` / `Scene::video_owned` — FFmpeg-backed (`FfmpegDecoder` with `-hwaccel auto`) or custom `VideoDecoder` playback via `VideoPlayer` into a `MemorySlot`.

### Node properties and ownership

Every builder method accepts plain values (`Signal::constant`, zero reactive overhead) or reactive `Signal<T>` / `&Signal<T>` via `IntoSignal`. Attach reactive lifetimes with `.keep(keep)` or `.own(resource)` so effects and animations drop automatically when `scene.remove(node)` removes the subtree.

## Layout model

1. **Anchors and margins.** `Anchors` supports `fill(inset)`, `center()`, edge offsets (`left`, `right`, `top`, `bottom`), `h_center`, and `v_center`, plus `Margins`.
2. **Containers.** `Node::row(spacing)`, `Node::column(spacing)`, `Node::grid(columns, h_gap, v_gap)`, `Node::flow(h_gap, v_gap)`, and `Node::stack()` arrange children automatically and publish `implicit_size()`.
3. **Constraints.** `Node::min_size`, `max_size`, `fill_width`, `fill_height`, and `alignment` control space distribution inside rows, columns, and grids.
4. **Logical units (`Scene::set_ui_scale`).** Views author in logical units; `set_ui_scale(signal)` composes with the Wayland output scale so geometry, hit testing, and scrolling stay in logical units while quads and borders snap cleanly to device pixels with a single rounding pass at the surface boundary.

## Virtualised lists, scrolling and repeaters

- `Scene::repeater(parent, list_signal, build_item)` mounts keyed children from a `ListSignal<T>` and cleans up removed subtrees automatically.
- `Scene::loader(parent, active, build)` mounts and tears down a subtree lazily.
- `Flickable` and `Scene::scroll_view` provide inertial touch/wheel scrolling with Qt-exact `flickBoost` multi-flick velocity scaling and edge deceleration.
- `Scene::list_view` and `ListViewConfig::grid` virtualise large models (only visible items or grid lines exist in the arena), supporting `current_index`, `Smoothed`-driven `set_highlight`, and Qt-style `ListTransitions` (`add`, `remove`, `displaced`).

## Text shaping, bidi/RTL and IME

Text shaping uses `cosmic-text` and `unicode-bidi`:

- Automatic implicit alignment for RTL paragraphs (first strong RTL character aligns right unless `h_align` was explicitly set).
- `HAlign::{Left, Center, Right, Justify}`, `WrapMode`, `Elide`, and `Capitalization::{Mixed, Upper, Lower, Capitalize, SmallCaps}` (70 % synthetic small caps).
- `Scene::text_input` (single-line) and `Scene::text_edit` (multi-line wrapping) support visual-line navigation with goal column, multi-line selection, pointer drag selection, `Ctrl+Z` / `Ctrl+Shift+Z` / `Ctrl+Y` undo/redo, system clipboard integration (`Scene::set_clipboard_backend`), and `zwp_text_input_v3` inline preedit (`Scene::ime_event`, `Scene::ime_cursor_rect`, `TextInput::apply_ime`).

## Input, focus and drag-and-drop

- **Pointer and hover.** `MouseArea` handles enter/leave, clicks, double-clicks, and scroll deltas; `Node::on_pointer` delivers raw `PointerEvent` (`Press`, `Drag`, `Release`); `Node::cursor(CursorShape)` sets the Wayland cursor shape.
- **Keyboard focus.** `Node::focusable(true)` + `Node::on_key` + `Scene::set_focus(node)` route keyboard events through the focused node up to its ancestors.
- **Drag and drop.** `Node::drag_source(DragSource)` (10 px threshold, Escape cancel, click pass-through) and `Node::drop_area(DropArea)` (key filters, `contains_drag`, `drag_position`, `Copy`/`Move`/`Link` negotiation) unify in-app drags and external Wayland `wl_data_device` drags (`Scene::drag_enter/motion/leave/drop`).
- **Hit regions and opaque rects.** `Scene::input_region` computes surface input masks; `Scene::opaque_rects` extracts unclipped, opaque axis-aligned quads for `wl_surface::set_opaque_region`.

## Incremental layout and profiling

`Scene::frame()` is a no-op (`changed: false`) when no tracker is dirty:

- **Paint-only dirty split.** Changing colour, opacity, or transforms rebuilds the display list without running layout.
- **Boundary relayout and display-list reuse.** Nodes with explicit width and height act as layout boundaries; changes inside them relayout only that subtree, and unchanged boundary subtrees reuse their cached display-list slice verbatim.
- **Statistics.** `Scene::stats()` publishes `FrameStats` (layout time, display-list time, primitive count, FPS) at most twice per second; `acanthus_widgets::profiler::overlay` renders it live.
