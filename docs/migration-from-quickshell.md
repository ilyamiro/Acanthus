# Migrating from Quickshell and Qt Quick to Acanthus

This guide maps Quickshell and Qt Quick (QML) concepts onto Acanthus Rust APIs and `.acn` markup, documents data-directory and environment-variable compatibility rules so existing shell users migrate without losing state, and walks through two real QML files mechanically ported to `.acn` and verified by view tests in `crates/acanthus-markup/tests/migration_port.rs`.

## Concept mapping

### Surfaces and windows

| Quickshell / Qt Quick | Acanthus Rust API | `.acn` / CLI host |
|---|---|---|
| `PanelWindow` (`WlrLayershell`) | `App::per_output` + `LayerConfig` (`Layer::{Background, Bottom, Top, Overlay}`, `Anchor`, `exclusive_zone`, `keyboard_interactivity`) | Host surface configuration + `acanthus run` |
| `Variants { model: Quickshell.screens }` | `App::per_output` / `App::per_output_lazy` + `App::outputs()` | Per-output host binding |
| `LazyLoader` | `App::per_output_lazy` + `LazyGate`, `Scene::loader` | Conditional `visible` / `Repeater` |
| `PopupWindow` (`xdg_popup`) | `App::popup(PopupConfig)` + `acanthus_app::menu::{context_popup, submenu_popup}` | `Menu`, `Dropdown`, `PopupFrame` |
| `FloatingWindow` (`xdg_toplevel`) | `App::window(WindowConfig)` + `AppHandle::window_command` | `acanthus preview`, `acanthus run` |
| `WlSessionLock` | `App::lock(LockConfig)` + `Signal<LockPhase>` + `AppHandle::unlock` | Dedicated lock binary (see `examples/probe-lock`) |
| `ScreencopyView` | `App::capture(&OutputInfo, CaptureConfig)` + `acanthus_widgets::screencopy::screencopy_view` | `Image` / `MemorySlot` |
| `Region` input mask | `Scene::input_region` + `acanthus_app::dismiss::bind_input_region` | Derived from active bounds |
| `HyprlandFocusGrab` | `xdg_popup` grab (`PopupConfig::grab`) + `acanthus_app::dismiss` | `Popup` trait + `Actions::escape` |
| `IdleInhibitor` / `IdleMonitor` | `acanthus_wayland::idle_inhibit`, `acanthus_services::platform::idle` | Service signal |
| `GlobalShortcut` | `acanthus_services::platform::shortcuts` + `acanthus_app::Keybindings` | `Actions` verbs |

### Scene graph, layouts and widgets

| Qt Quick / Controls | Acanthus Rust API | `.acn` component |
|---|---|---|
| `Item` | `Node::item()` | `Item { ... }` |
| `Rectangle` (`radius`, `border`, `color`) | `Node::rect().color(...).radius(...).border(...)` | `Rect { color; radius; border_width; border_color }` |
| `Text` (`Text.StyledText`, `font.*`, `wrapMode`) | `Node::text(...)`, `Node::styled(...)`, `WrapMode`, `Capitalization` | `Text { text; color; font_family; font_size; font_weight; wrap }` |
| `Image` (`fillMode`, `mipmap`, `AnimatedImage`) | `Node::image(...)`, `FillMode`, `.mipmap(true)`, `.animated(true)` | Image widgets / `WallpaperBlur` |
| `RowLayout` / `ColumnLayout` / `GridLayout` / `Flow` | `Node::row(gap)`, `Node::column(gap)`, `Node::grid(...)`, `Node::flow(...)` | `Row { spacing }`, `Column { spacing }` |
| `anchors.fill: parent` / `anchors.centerIn: parent` | `.anchors(Anchors::fill(0.0))` / `.anchors(Anchors::center())` | `fill: true` / `center: true` / `left` / `right` / `top` / `bottom` |
| `Repeater { model: N; delegate: ... }` | `Scene::repeater` + `ListSignal` | `Repeater { count: expr  Child { ... } }` (static or reactive) |
| `ListView` / `GridView` / `ScrollView` / `Flickable` | `Scene::list_view`, `ListViewConfig::grid`, `Scene::scroll_view`, `Flickable` | Rust view builder or widget container |
| `MouseArea` / `HoverHandler` | `MouseArea::new()`, `Node::on_pointer`, `Node::cursor` | `on_click: ...` on primitives and controls |
| `DragHandler` / `Drag` / `DropArea` | `DragSource`, `DropArea`, `AppHandle::start_drag` | Rust drag/drop wiring |
| `Canvas` / `Shape` | `Node::canvas(move \|p: &mut Painting\| ...)` + `Path` | `Chart`, `Sparkline`, `WaveSeek`, `FluidWave`, `Spinner` |
| `ShaderEffect` | `Node::shader(ShaderEffect::..., params)` + `register_app_effects` | Rust shader nodes |
| `Video` / `MediaPlayer` | `VideoPlayer` + `FfmpegDecoder` + `Scene::video_owned` | `Video { source; playing; looping; muted; fill_mode }` |
| `TextInput` / `TextEdit` | `Scene::text_input` / `Scene::text_edit` (multi-line, undo, IME) | `SearchField`, `TextArea` |
| `Switch` / `Slider` / `CheckBox` / `RadioButton` / `TabBar` / `Dialog` / `Menu` / `ToolTip` / `ProgressBar` / `BusyIndicator` / `SpinBox` | `acanthus_widgets::*` | `Toggle`, `Switch`, `Slider`, `Checkbox`, `RadioGroup`, `Tabs`, `Dialog`, `Menu`, `Tooltip`, `ProgressBar`, `Spinner`, `NumberSelector`, `TimeSelector`, `Dropdown`, `PopupFrame`, `IconButton`, `ScrollBar`, `Marquee` |

### Animations and motion

| Qt Quick | Acanthus Rust API | `.acn` syntax |
|---|---|---|
| `Behavior on opacity { NumberAnimation { duration: 250; easing.type: Easing.InOutQuad } }` | `node.animate(Prop::Opacity, Motion::tween(250, Easing::InOutQuad))` | `Behavior on opacity { Tween { duration: 250; easing: "InOutQuad" } }` |
| `Behavior on x { SpringAnimation { spring: 3; damping: 0.25 } }` | `node.animate(Prop::X, Motion::spring(SpringParams::new(3.0, 0.25)))` | `Behavior on x { Spring { spring: 3.0; damping: 0.25 } }` |
| `SmoothedAnimation` | `acanthus_anim::Smoothed` | Used internally by `ListView` highlight |
| `SequentialAnimation` / `ParallelAnimation` / `PauseAnimation` | `Sequential`, `Parallel`, `Pause`, `Loop` in `acanthus_anim` | Rust controller / `Keep` |
| `OpacityAnimator` / `XAnimator` (render-thread) | `acanthus_scene::tracks::{RenderTrack, RenderTrackThread, AnimatorProp}` | Automatic for animator-eligible props |
| Manual reduced-motion checks | `acanthus_anim::set_reduced_motion(true)`, `Theme::tokens` (`FAST`/`BASE`/`SLOW`), `PortalSettings` | `acanthus run --reduced-motion` |

### Services, IPC, state and CLI

| Quickshell | Acanthus |
|---|---|
| `Quickshell.Services.Mpris` | `acanthus_services::platform::mpris` |
| `Quickshell.Services.Notifications` | `acanthus_services::platform::notifications` |
| `Quickshell.Services.Pipewire` | `acanthus_services::platform::pipewire` |
| `Quickshell.Services.SystemTray` | `acanthus_services::platform::tray` (SNI + `dbusmenu`) |
| `Quickshell.Services.UPower` | `acanthus_services::platform::upower` + `power_profiles` |
| `Quickshell.Services.Polkit` / `Pam` | `acanthus_services::platform::{polkit, pam}` |
| `Quickshell.Bluetooth` / `Networking` | `acanthus_services::platform::{bluetooth, network}` |
| `Quickshell.Hyprland` / `I3` / `Niri` | `acanthus_services::platform::compositor` (Hyprland, Sway, Niri, Mango) |
| `DesktopEntries` | `acanthus_services::platform::desktop` + `AppMatcher` |
| `SystemClock` | `acanthus_runtime::Clock` |
| `Process` / `execDetached` | `acanthus_io::{Process, exec_detached}`, `acanthus_services::kit::Exec` |
| `FileView` / `JsonAdapter` | `acanthus_io::{Watch, atomic_write}`, `acanthus_runtime::Config::section`, `kit::Store` |
| `IpcHandler` / `qs ipc call` | `acanthus_io::{IpcServer, IpcClient}`, `Actions::serve`, `acanthus ipc show\|call\|prop` |
| `I18n.t("key")` | `acanthus_runtime::I18n` + `acanthus_markup::bind_i18n` -> `t("key")` (compile-time checked) |
| `ThemeBackend.<role>` | `Theme::role("base")` / `PropSpec::themed` (automatic defaults) |
| `rootObj.s(px)` manual scaling | `Scene::set_ui_scale(signal)` (single rounding at surface boundary; drop manual `s(...)` calls) |
| `qs -c <name>` / `qs list` / `qs kill` | `acanthus run -c <name>` / `acanthus list` / `acanthus kill` / `acanthus reload` / `acanthus log` / `acanthus report` |

### Behavioural differences to watch for

1. **No JavaScript blocks.** QML `function` bodies and imperative statements move to Rust controllers (`Actions` handlers or `Scope` signals). `.acn` expressions stay pure, typed, and compile-time checked with did-you-mean hints.
2. **No per-literal `s(...)` scaling.** In QML shells every size was multiplied by `s(14)`. Acanthus applies `Scene::set_ui_scale` uniformly in logical units, avoiding cumulative rounding drift.
3. **Synchronous glitch-free signals.** `Memo` and `Effect` flush in topological height order, so diamond dependencies never run an effect with half-updated state.
4. **Explicit theme tokens.** Widgets bind colour and spacing/radius defaults automatically via `Registry::with_colors` and `Registry::with_scales`; remove redundant per-widget colour boilerplate unless overriding a role.
5. **Slider range.** `Slider` operates on `0..=100`; map arbitrary numeric domains (such as `250..=10000` ms) in the binding expression or use `NumberSelector` when exact numeric bounds and steps are desired.

## Data-directory and environment compatibility rules

When porting an existing Quickshell application such as Serpantinum onto Acanthus, **user data stays in place** while environment variable names drop all `QS_*` prefixes:

1. **Application identity (`AppId`).** Pass `AppId { name: "serpantinum", env_prefix: "SERPANTINUM" }` into `acanthus_io::Dirs` and `acanthus_runtime::Paths`. Engine crates never hard-code application names.
2. **Persistent directories stay identical.** Configuration, cache, state, and runtime files keep the same XDG paths and JSON formats so existing users upgrade untouched:
   - `~/.config/serpantinum/settings.json` (read through `Config::section::<T>` and `Config::section_with` with `acanthus_runtime::lenient` parsers for legacy QML truthiness and stringified numbers)
   - `~/.cache/serpantinum/` (cached images, wallpaper thumbnails, generated colour palettes `colors.json` and `matugen_colors.json`, replacing older `qs_colors.json` / `qs_matugen_colors.json` only after migration)
   - `~/.local/state/serpantinum/` (focus time, launch stats, clipboard/notification history)
   - `$XDG_RUNTIME_DIR/serpantinum/` (IPC sockets, instance markers)
3. **Environment overrides drop `QS_*`.** Replace every legacy `QS_*` environment variable with `<ENV_PREFIX>_*` (for example `SERPANTINUM_ASSETS`, `SERPANTINUM_DIR`, `SERPANTINUM_CONFIG`). `scripts/check-layers.sh` enforces that engine sources never contain `QS_` or application names.
4. **System clipboard replaces `cliphist` + `wl-paste --watch`.** Use `App::clipboard` (`ext-data-control-v1` / `zwlr_data_control_v1`) wired to `Scene::set_clipboard_backend` instead of spawning external shell watchers.

## Mechanical port validation: two real QML files

Both ports below are compiled and exercised in `crates/acanthus-markup/tests/migration_port.rs`.

### Port 1: Screen dim overlay (`Dim.qml` -> `dim.acn`)

Original QML pattern (`Dim.qml`): a full-screen `PanelWindow` overlay holding a black `Rectangle` whose `opacity` animates with `Behavior on opacity { NumberAnimation { duration: 250; easing.type: Easing.InOutQuad } }`, hidden when `opacity == 0`, with a `MouseArea` emitting `clicked()` when `active && blockInput`.

Mechanically ported `.acn`:

```acn
acn 0
Rect {
    id: dim_rect
    fill: true
    color: #000000
    opacity: dim.active ? dim.opacity : 0.0
    visible: dim.active || dim_rect.opacity > 0.0
    Behavior on opacity {
        Tween {
            duration: 250
            easing: "InOutQuad"
        }
    }
    on_click: dim.block_input ? action("dim_click") : null
}
```

What changed mechanically:
- `Scope` + `Variants` + `PanelWindow` move to `App::per_output` with `Layer::Overlay` and `exclusive_zone(-1)` in the host module; the `.acn` file describes the scene tree.
- `anchors.fill: parent` becomes `fill: true`.
- `NumberAnimation { duration: 250; easing.type: Easing.InOutQuad }` becomes `Tween { duration: 250; easing: "InOutQuad" }`.
- `MouseArea { onClicked: dimScope.clicked() }` becomes `on_click: dim.block_input ? action("dim_click") : null`.

### Port 2: Bar autohide settings section (`BarAutohideSection.qml` -> `bar_autohide.acn`)

Original QML pattern (`BarAutohideSection.qml`): a `SettingsGroup` with translated title and description (`I18n.t(...)`), a `Toggle` bound to `tab.autohide`, and a conditional sub-setting row revealed when `autohide` is enabled containing a timeout slider (`250..10000` ms) with formatted value label (`Math.round(v) + " ms"`).

Mechanically ported `.acn`:

```acn
acn 0
Column {
    id: section
    width: 420
    spacing: 10
    Row {
        id: header_row
        spacing: 12
        Column {
            width: 340
            spacing: 2
            Text {
                id: title_text
                text: t("guide.bar.autohide.title")
                font_size: 14
                font_weight: 600
            }
            Text {
                id: desc_text
                text: t("guide.bar.autohide.desc")
                font_size: 12
            }
        }
        Toggle {
            id: autohide_toggle
            checked: tab.autohide
            on_toggle: value ? action("open", "autohide") : action("close", "autohide")
        }
    }
    Row {
        id: timeout_row
        visible: tab.autohide
        spacing: 12
        Text {
            id: timeout_label
            width: 140
            text: t("guide.bar.timeout.title")
            font_size: 13
        }
        Slider {
            id: timeout_slider
            width: 220
            height: 18
            value: (tab.autohide_timeout - 250) / 97.5
            on_moved: set_timeout(round(250 + value * 97.5))
            on_drag_finish: action("flush")
        }
    }
}
```

What changed mechanically:
- `I18n.t("...")` becomes `t("...")`, validated against the loaded language JSON at compile time via `bind_i18n`.
- Redundant per-widget theme colour bindings (`accentColor: ThemeBackend.mauve`, `baseColor: ThemeBackend.surface1`, ...) disappear because `Registry::with_colors` supplies them from `Theme`.
- `rootObj.s(...)` scaling calls disappear because `Scene::set_ui_scale` scales logical units at the surface.
- `onToggled` becomes `on_toggle` dispatching through `Actions`; `Draggable` becomes `Slider` with `on_moved` and `on_drag_finish`.
