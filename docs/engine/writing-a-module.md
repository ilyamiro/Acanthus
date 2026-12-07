# Writing a module

`acanthus-app` defines the application framework and module contract so shells and desktop apps are built from small, independently testable modules rather than a monolithic `main()`.

## The module contract

Each feature (a bar, a dock, a popup, a settings panel, a service integration) is one module following a five-file layout:

| File | Responsibility | Test environment |
|---|---|---|
| `model.rs` | Pure data types, formatting, and state maths. | Plain unit tests, zero engine dependencies. |
| `controller.rs` | Reactive `Signal` state machine driven through a `Host` trait. | Deterministic unit tests with a fake `Host`. |
| `host.rs` | Connects the controller to real `acanthus-services` and `acanthus-wayland` surfaces. | Thin glue; no business logic. |
| `view.rs` | Builds `acanthus-scene` nodes or compiles `.acn` markup. | `Scene` layout/input tests and `Headless` pixel tests. |
| `tests.rs` | End-to-end model, controller, and view tests. | Runs in `cargo nextest` without a compositor. |

Scaffold a new module with:

```sh
cargo xtask new-module <name> [--dir <parent>]
```

It generates `mod.rs`, `model.rs`, `controller.rs`, `host.rs`, `view.rs`, and `tests.rs` with two passing starter tests.

## Registering modules with `Module<Cx>` and `Provided`

Implement `Module<Cx>` for each feature and start them in dependency order using `start_all`:

```rust
use acanthus_app::{Module, Provided, Running, start_all};
```

1. **`name(&self) -> &'static str`** is stable and appears in logs and crash reports (`CrashContext`).
2. **`start(&self, app, cx) -> Result<Box<dyn Running>, ...>`** registers surfaces, actions, and bindings, returning a `Running` handle that owns every `Scope`, `Keep`, `Watch`, and service handle. Dropping `Running` stops the module cleanly.
3. **`Provided`** is a typed dependency map: producer modules call `cx.provide(controller)`, consumer modules call `cx.require::<T>()` (returning an error naming the missing type) or `cx.get::<T>()` for optional integrations.

## Demand-started services with `Slot<T>`

Wrap optional or heavy services in `Slot<T>`:

- `Slot::new(init)` starts the service on first `get_or_start()` and keeps it alive.
- `Slot::demand(init)` returns a weak-backed `Rc<T>` and drops (and therefore stops) the service worker as soon as the last caller drops its handle — ideal for popups that only need Bluetooth scanning or PipeWire streams while open.

## Actions, popups and dismissal

Register user commands once in `acanthus_app::Actions`:

- `Actions::register(names, group, handler, close)` supports aliases, exclusive groups, and `Verb::{Open, Close, Toggle}`.
- `Actions::register_typed::<A: FromStr>` parses typed arguments (empty string -> `None`; invalid input logged and ignored).
- `Actions::serve(ipc, "actions", "handleCommand")` exposes all actions over Unix-socket IPC (`acanthus ipc call`).
- `acanthus_markup::bind_actions(&mut functions, &actions)` exposes the exact same registry to `.acn` files as `action(command, target?, extra?)` with compile-time name checking.
- `acanthus_app::Keybindings` maps keyboard chords to `Actions` verbs and registers them with the compositor or GlobalShortcuts portal.

For popup modules, implement `acanthus_app::Popup` (`names`, `group`, `is_open`, `open`, `close`) and register via `Actions::add`:

- Opening one popup automatically closes other popups in the same exclusive group.
- `acanthus_app::popup::closing_on_escape(close, keys)` centralises Escape dismissal so individual views never duplicate key handling.
- `acanthus_app::dismiss::{Spec, attach, bind_input_region}` handles click-outside dismissal on full-output layer surfaces while keeping a reserved strip (such as a bar) interactive.

## Typed settings (`Config::section`)

Never parse raw JSON by hand in a module. Define a `#[derive(Deserialize, Default)]` struct and subscribe via `acanthus_runtime::Config`:

- `Config::section::<T>("path.in.json")` hot-reloads on file edits, retains the last valid value on syntax/type errors, publishes `errors`, and exposes `Section::select(|s| s.field)` returning per-field `Memo`s so unrelated edits never re-run a view.
- `Section::schema()` exports paths, field names, JSON types, and default values for schema-driven settings UIs (see `examples/probe-settings`).
- `Config::section_with(paths, shape)` handles legacy multi-path layouts, and `acanthus_runtime::lenient` (`truthy`, `switch`, `number`, `integer`, `text`) provides `deserialize_with` helpers for tolerant configs.

## Supervision and crash reporting

`acanthus_app::install_crash_handler(report_dir, journal_path)` installs panic and POSIX fatal signal hooks that record the active module stage, last dispatched action, active `PluginId`, `ACANTHUS_DISTRIBUTOR`, and backtrace into a report file and `crashes.json`. Pair it with `acanthus run --supervise` (exponential restart backoff) and `Watchdog` for automatic recovery.
