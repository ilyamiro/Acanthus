# Wayland surfaces and platform protocols

`acanthus-wayland` bridges `acanthus-scene` and `acanthus-render` onto Wayland using `calloop` and `smithay-client-toolkit`. It is compositor-agnostic (Hyprland, Sway, Niri, MangoWC): every optional protocol is probed at runtime from the Wayland registry rather than assumed.

## Event loop and `App`

`App::new()` connects to the Wayland display, creates the `calloop` event loop, and shares one `Gpu` across every surface created on it:

- `app.loop_handle()` exposes the `calloop::LoopHandle` for registering IPC servers (`IpcServer`), file watches (`Watch`), timers, and service channels.
- `app.on_update(callback)` registers a per-iteration hook with mutable access to each surface's `Scene` (`state.scene_mut(surface)`), used by `acanthus-cli` to poll `Hot` live reloads and sample `FrameStats`.
- When idle (no dirty scenes, no active animations, no pending events), `app.run()` blocks inside `calloop` with zero CPU wakeups.

## Layer surfaces (`wlr-layer-shell`)

Panels, bars, docks, overlays, notifications, and desktop widgets are created on layer surfaces using `LayerConfig`:

- `App::per_output(config_fn, build_fn)` creates one layer surface per monitor and automatically mounts/tears down surfaces as monitors connect or disconnect.
- `App::per_output_lazy(config_fn, gate, build_fn)` pairs with `LazyGate`: the Wayland surface and GPU swapchain are not created until `gate` opens, and are destroyed when closed, keeping idle VRAM and memory minimal.
- `LayerConfig` configures `namespace`, `Layer::{Background, Bottom, Top, Overlay}`, `Anchor` edges, `size`, `margin`, `exclusive_zone`, and `KeyboardInteractivity` (`None`, `OnDemand`, `Exclusive`).
- `Scene::input_region` updates `wl_surface::set_input_region` reactively for click-through overlays and autohide edge triggers; `Scene::opaque_rects` updates `wl_surface::set_opaque_region`.

## Popups (`xdg_popup`)

`App::popup(parent, PopupConfig, build_fn)` opens compositor-positioned popup menus (context menus, tray menus, nested submenus) with anchor rectangle, gravity, constraint adjustment (flip/slide), and optional compositor pointer/keyboard grab (`PopupConfig::grab`). `acanthus_app::menu::{context_popup, submenu_popup}` compute standard menu anchor configs.

## Floating windows (`xdg_toplevel`)

`App::window(WindowConfig, build_fn)` creates a regular desktop application window and returns `(SurfaceId, Signal<WindowState>)`. `WindowConfig` configures `title`, `app_id`, initial `size`, `min_size`/`max_size`, `Decorations`, and `on_close`. `AppHandle::window_command` dispatches `Move`, `Resize(ResizeEdge)`, `Maximize`, `Fullscreen`, `Minimize`, `SetTitle`, and `Close`.

## Session lock (`ext-session-lock-v1`)

`App::lock(LockConfig, build_fn)` locks the Wayland session, creates one lock surface per output (reconciling output hotplug automatically), and publishes `Signal<LockPhase>` (`Unlocked`, `Locking`, `Locked`, `Denied`, `Lost`). Calling `AppHandle::unlock()` unlocks cleanly (waiting for confirmation if still `Locking`). Per the protocol, if a lock client exits unexpectedly the compositor keeps the session locked; run lock screens in a dedicated binary (`examples/probe-lock`) so a shell crash never unlocks the desktop.

## Screen capture, clipboard, DnD and IME

- **Screen capture (`App::capture`, `App::can_capture`).** Uses `ext-image-copy-capture-v1` with `wlr-screencopy-unstable-v1` (v1–v3) fallback over reusable `wl_shm` buffers with stride/y-invert conversion, frame-rate pacing, and retry backoff. Displays cleanly via `acanthus_widgets::screencopy::screencopy_view` backed by `MemorySlot`.
- **System clipboard (`App::clipboard`).** Uses `ext-data-control-v1` with `zwlr_data_control_v1` fallback to watch and write clipboard selections (bounded 16 MiB pipe reads on the loop, background writer thread). Wire it to any scene via `Scene::set_clipboard_backend` so `TextInput`/`TextEdit` copy/cut/paste use the desktop clipboard directly.
- **Drag and drop (`wl_data_device`).** Incoming drags translate into `Scene::drag_enter/motion/leave/drop` for `DropArea` nodes; outgoing drags start via `AppHandle::start_drag` returning `Signal<DragOutcome>`.
- **Input methods (`zwp_text_input_manager_v3` / `zwp_text_input_v3`).** Automatically enables/disables IME when a `TextInput`/`TextEdit` node gains or loses focus, syncs `Scene::ime_cursor_rect`, and forwards preedit, commit, and delete-surrounding events into `Scene::ime_event`.
- **Fractional scale and viewporter.** Uses `wp-fractional-scale-v1` and `wp-viewporter` with automatic integer `wl_output` scale fallback.
- **Idle inhibit.** `idle_inhibit` holds `zwp_idle_inhibit_manager_v1` inhibitors tied to a surface lifetime.
