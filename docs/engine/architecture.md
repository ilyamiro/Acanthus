# Architecture

Acanthus is structured as a layered Rust workspace where every crate has a single responsibility and never depends on a later layer. Applications and `.acn` configurations sit strictly above the engine; the engine never names an application or hard-codes application paths.

## Crate layering

```
acanthus-core
  ├── acanthus-anim
  ├── acanthus-color
  └── acanthus-image
        └── acanthus-scene
              └── acanthus-render
                    └── acanthus-wayland
                          ├── acanthus-io
                          ├── acanthus-runtime
                          └── acanthus-services
                                └── acanthus-widgets
                                      └── acanthus-app
                                            └── acanthus-markup
                                                  ├── acanthus-cli
                                                  ├── acanthus-dylib
                                                  └── acanthus (facade)
```

| Crate | Responsibility |
|---|---|
| `acanthus-core` | Fine-grained reactive signals, memos, effects, scopes, `ListSignal`, geometry (`Vec2`, `Rect`, `Affine2`), `Color`, `scaled` rounding. |
| `acanthus-anim` | Qt-exact easing curves, `Tween`, `Spring`, `Smoothed`, `Sequential`/`Parallel`/`Loop`, `Animated<T>`, `Keep`, reduced-motion switch. |
| `acanthus-color` | Material You colour science (HCT, quantiser, dynamic schemes) matching `matugen` output. |
| `acanthus-image` | Async image decoding (raster, SVG, animated GIF/WebP), icon theme lookup, `MemorySlot`, `Painting`/`Path` canvas rasterisation via `tiny-skia`. |
| `acanthus-scene` | Retained node arena, layout engine, text shaping/RTL/StyledText/IME, display-list builder, hit testing, input/DnD, `VideoPlayer`, `RenderTrackThread`. |
| `acanthus-render` | Shared wgpu/Vulkan `GpuContext`, per-surface renderer, SDF quads, R8/RGBA LRU glyph atlas, offscreen layers, `LayerEffect`, built-in & app `ShaderEffect`s. |
| `acanthus-wayland` | `calloop` + `smithay-client-toolkit` event loop, layer surfaces, popups, toplevels, session lock, screencopy, clipboard, DnD, `text-input-v3`, fractional scale. |
| `acanthus-io` | `AppId`-derived `Dirs`, `Process`, `exec_detached`, inotify `Watch`, `atomic_write`, line-JSON Unix-socket `IpcServer`/`IpcClient`. |
| `acanthus-runtime` | `Paths`, hot-reloading `Config` + typed `Section<T>` + `lenient` parsers, `I18n`, `Clock`, `Theme` + `Tokens`, `Scaler`, font catalog. |
| `acanthus-services` | `kit` helpers (`Exec`, `Http`, `Store`, `Feed`, `Daemon`, `Notifier`) and `platform` native Linux services behind optional Cargo features. |
| `acanthus-widgets` | Theme-driven widgets and scene primitives implementing the `Component`/`Props`/`Registry` contract. |
| `acanthus-app` | Module framework (`Module`, `Provided`, `Slot`, `Actions`, `Popup`, `dismiss`, `Keybindings`), crash reports, `PerfReport`, native plugins, containment, `Headless` test harness. |
| `acanthus-markup` | `.acn` lexer, error-recovering parser, typed expression evaluator, compiler to scene nodes, `Hot` live reloader, `bind_actions`, `bind_i18n`. |
| `acanthus-cli` | The `acanthus` binary (`check`, `fmt`, `new`, `preview`, `run`, `shot`, `ipc`, `reload`, `log`, `report`, `plugin`, `lsp`, `grammar`, `complete`, `docs`). |
| `acanthus-dylib` / `acanthus` | Shared `dylib` packaging and opt-in `dynamic` facade crate so native plugins share one instance of all engine globals and TLS state. |

`scripts/check-layers.sh` enforces workspace boundaries, licence consistency (`AGPL-3.0-or-later`), crate-local `include_str!`/`include_bytes!`, and zero application names in engine crates.

## Threading model

- **UI thread (single-threaded, `!Send`).** `Signal`, `Effect`, `Memo`, `Scene`, and the `calloop` Wayland event loop live on one thread. Because reactive state is thread-local, reads and writes need no mutexes or atomic overhead.
- **Background workers.** Blocking or I/O-bound work — D-Bus services (shared `async-executor`), image decoding, video demux/decode (`VideoPlayer`), HTTP/process feeds, clipboard pipe transfers — runs on dedicated worker threads and delivers results to the UI thread through `calloop` channels.
- **Render-side animation tracks.** `RenderTrackThread` (`acanthus-scene::tracks`) advances render-only animations (translation, scale, rotation, opacity) at the output refresh rate even if the UI thread stalls, and parks on a `Condvar` with zero CPU wakeups when idle.
- **Zero-CPU idle loop.** When no surface is dirty, no animation is active, and no visible consumer holds a timer, `calloop` blocks without a timeout.

## Shared GPU context and resource economy

Every surface in a process shares a single `GpuContext` per swapchain texture format. Text masks use single-channel `R8` atlas pages (switching to `RGBA` pages only for colour emoji) with LRU eviction. Offscreen layer textures are freed when their owning node becomes invisible. Lazy per-output surfaces (`App::per_output_lazy` + `LazyGate`) avoid creating Wayland surfaces or swapchains until a popup actually opens.

## Native plugins and containment

Acanthus supports native Rust plugins loaded as `.so` shared libraries (`acanthus_app::plugin` + `acanthus-dylib`):

1. **Shared engine image.** Host and plugins link against `libacanthus_dylib.so` (via `acanthus` with the `dynamic` feature) so `Signal`, `Scene`, `Registry`, and `CURRENT_PLUGIN` thread-local state are identical across the FFI boundary.
2. **Exact build-id verification.** Every plugin exports `acanthus_build_id()` and `acanthus_register(...)` via the `plugin!` macro. The loader verifies exact `BuildId` equality (version, git commit, rustc, features, and `panic = "unwind"`) before calling registration.
3. **Namespaces and dependency order.** `PluginManifest` (`plugin.toml`) declares `requires` (topologically sorted by `resolve_load_order`) and exports registered through `PluginRegistrar` under `<plugin>.<item>`, preventing collisions with built-ins or sibling plugins.
4. **Containment and supervision.** Effects and scopes created by a plugin carry its `PluginId`. `PluginContainment` wraps plugin callbacks with `catch_unwind`; a panicking plugin has its scope torn down and is quarantined without crashing the host. Fatal signals (`SIGSEGV`, `SIGABRT`, etc.) are captured by `install_crash_handler`, blaming the active `CURRENT_PLUGIN` in `crashes.json`; two strikes within the configured window disable the offending plugin on restart under `acanthus run --supervise`, or enter `--safe-mode`.
