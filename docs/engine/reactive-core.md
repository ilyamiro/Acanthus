# Reactive core

`acanthus-core` provides a synchronous, fine-grained, glitch-free reactive graph inspired by Qt Quick property bindings and Solid/Leptos signals. Everything in the scene graph, layout engine, animations, widgets, and `.acn` compiler builds on it.

## Core primitives

### `Signal<T>` and `Signal::constant`

A `Signal<T>` is a cheaply cloneable (`Rc`-backed, `!Send`) reactive cell:

```rust
use acanthus_core::Signal;

let count = Signal::new(0i32);
count.set(1);
count.update(|v| *v += 1);
let tracked = count.get();         // subscribes the current Effect/Memo/Tracker
let raw = count.get_untracked();   // reads without subscribing
```

`Signal::set` skips notifications when `T: PartialEq` and the new value equals the old value (use `set_always` or `set_if_changed` where needed).

For static values that never change — such as literal layout constants or default `Node` properties — use `Signal::constant(value)`. Constant signals carry no subscriber table and bypass thread-local dependency tracking completely (`Signal::is_static()` returns `true`). `IntoSignal` uses `Signal::constant` automatically for plain values so static scene nodes pay zero reactive overhead.

### `Memo<T>`

`Memo<T>` caches a derived computation and recomputes only when one of its read signals changes. Downstream readers are notified only if the new output differs from the cached value:

```rust
use acanthus_core::{Memo, Signal};

let width = Signal::new(100.0f32);
let height = Signal::new(40.0f32);
let area = Memo::new({
    let (w, h) = (width.clone(), height.clone());
    move || w.get() * h.get()
});
assert_eq!(area.get(), 4000.0);
```

### `Effect` and `Scope`

An `Effect` runs immediately once, records every `Signal` or `Memo` read inside its closure, and re-runs automatically whenever any dependency changes. Dropping an `Effect` unsubscribes and cancels it:

```rust
use acanthus_core::{Effect, Scope, Signal};

let label = Signal::new("ready".to_owned());
let mut scope = Scope::new();
scope.add(Effect::new({
    let label = label.clone();
    move || {
        let current = label.get();
        let _ = current;
    }
}));
// Dropping `scope` disposes every effect and resource stored in it.
```

Hold reactive lifetimes in a `Scope` or `acanthus_anim::Keep` attached to a scene node (`node.keep(keep)`) or module `Running` handle. A dropped effect stops running silently.

### `batch` and `untrack`

- `batch(|| { a.set(1); b.set(2); })` defers flushing until the outermost batch exits, so effects that read both `a` and `b` run once with the final values.
- `untrack(|| signal.get())` reads reactive state inside an effect or memo without adding a dependency edge.

### `Tracker`

`Tracker` is a lightweight dirty flag used by `Scene` layout and paint passes. Running `tracker.track(|| { ... })` records every signal read during the closure and flips `tracker.is_dirty()` to `true` when any of them changes, without running an arbitrary callback eagerly.

### `ListSignal<T>`

`ListSignal<T>` publishes keyed list mutations (`Push`, `Insert`, `Remove`, `Replace`, `Reset`) so `Scene::repeater` and `Scene::list_view` update only affected items and drive add/remove/displaced transitions.

## Glitch-free topological flush

Every effect and memo has a topological **height** equal to `1 + max(height of signals read)`. When a signal is written inside a `Signal::set` or `batch`, dirty effects are flushed in ascending height order (FIFO among ties). In a diamond dependency:

```
    source
    /    \
memo_a  memo_b
    \    /
    effect
```

`memo_a` and `memo_b` both run before `effect`, guaranteeing `effect` runs **once** with consistent values rather than observing a half-updated state. If an effect was created before a memo it later reads, heights self-correct on the next write.

## Geometry, colour and rounding helpers

`acanthus-core` also owns the value types shared across the entire stack:

- `Vec2`, `Rect`, `Affine2` (built on `glam`) for layout and transforms.
- `Color` with `hex`, `hexa`, `rgba`, `with_alpha`, `premultiplied`, `lighten`, `darken`, and `mix`.
- `scaled(logical: f32, factor: f32) -> i32`: the single rounding rule used when converting logical units to Wayland surface pixels.

## Plugin scoping

When running native plugins, `Scope::for_plugin(plugin_id)` and `Effect::new_in_plugin(plugin_id, f)` tag reactive subscriptions with a `PluginId`. During execution, `enter_plugin(plugin_id)` sets the thread-local `CURRENT_PLUGIN` guard so panics or fatal signals attribute accurately and `PluginContainment` can tear down a quarantined plugin's entire reactive graph cleanly.
