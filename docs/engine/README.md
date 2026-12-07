# Acanthus engine documentation

Acanthus is a Rust toolkit for building Wayland desktop shells and applications without Qt or Quickshell. It combines a fine-grained reactive signal core, Qt-compatible animations, a wgpu/Vulkan scene renderer, Wayland surface management, native Linux desktop services, a theme-driven widget library, an application framework, and the `.acn` declarative markup language with live hot reload.

## Guides

1. [Architecture](architecture.md) — crate layering, threading model, shared GPU context, native dynamic plugins, crash handling and containment.
2. [Reactive core](reactive-core.md) — `Signal`, `Signal::constant`, `Memo`, `Effect`, `Scope`, `batch`, `untrack`, `ListSignal`, height-ordered glitch-free flushes, and plugin scoping.
3. [Scene and layout](scene-and-layout.md) — node arena, anchors and layout containers, virtualised `ListView`/`GridView`, text shaping/RTL/IME, pointer/drag-and-drop input, `Canvas`, `Video`, logical scaling, and incremental relayout.
4. [Animation](animation.md) — Qt-exact easing curves, `Tween`, `Spring`, `Smoothed`, combinators, `Keep`, `Node::animate`, reduced motion, and stall-free `RenderTrackThread` animation.
5. [Rendering](rendering.md) — shared `GpuContext`, SDF rounded quads, R8/RGBA LRU glyph atlas, offscreen layers, `LayerEffect`, 19 built-in `ShaderEffect`s + app effects, `PresentPolicy::FullCommit`, device-lost recovery, and headless rendering.
6. [Surfaces](surfaces.md) — `acanthus-wayland` calloop + sctk `App`, layer-shell panels, `per_output_lazy`/`LazyGate`, `xdg_popup` grabs, `xdg_toplevel` windows, `ext-session-lock-v1`, screencopy, system clipboard, drag-and-drop, and `text-input-v3` IME.
7. [Services](services.md) — `acanthus-services` `kit` (`Exec`, `Http`, `Store`, `Feed`, `Daemon`, `Notifier`) and `platform` D-Bus / compositor / audio / network / power / tray / notification backends.
8. [Writing a module](writing-a-module.md) — the `acanthus-app` module contract (`model`/`controller`/`host`/`view`/`tests`), `cargo xtask new-module`, `Module<Cx>`, `Provided`, `Slot::demand`, `Actions`, `Popup` + `dismiss`, typed `Config::section`, and supervision.
9. [Writing a widget](writing-a-widget.md) — the `Component`/`Props`/`Registry` contract, theme colour and scale tokens, child slots, standard widget inventory, and view testing.
10. [Markup and CLI host](markup.md) — `.acn` syntax, typed expressions, `Behavior on`, `Repeater`, `t(...)` i18n, `action(...)`, `Hot` live reload, the `acanthus` CLI host, IPC, language server, and editor grammars.

## Reference documents

- [Migrating from Quickshell and Qt Quick](../migration-from-quickshell.md) — concept mapping, data-directory compatibility rules, and mechanically ported QML examples.
- [Performance baselines](../baselines.md) — benchmark results, memory/thread measurements, and binary sizes.
- [API surfaces](../api/) — per-crate frozen public API snapshots verified by `cargo xtask api --check`.
- Offline CLI guides via `acanthus docs [TOPIC]`: `acn-spec`, `acn-stability`, and `versioning`.

## Examples and probes

All runnable examples live under `examples/`:

- Starter examples: `hello-bar`, `hello-popup`, `hello-widget`, `notes`.
- Consumer readiness probes: `probe-bar`, `probe-popups`, `probe-dock`, `probe-lock`, `probe-wallpaper`, `probe-desktop-widget`, `probe-settings`, `probe-notify`, `probe-visualiser`, and `probe-composite`.

Every crate enforces `#![deny(missing_docs)]`; generate full API rustdoc locally with `nix-shell --run "cargo doc --no-deps --workspace"`.
