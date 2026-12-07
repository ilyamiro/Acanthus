# Animation

`acanthus-anim` implements Qt Quick-compatible timing, easing, spring physics, and declarative property animations, paired with render-thread animation tracks in `acanthus-scene::tracks` so animations keep their frame rate even if the UI thread stalls.

## Qt-exact easing and tweens

`Easing` implements Qt's easing curves (`Linear`, `InQuad`, `OutQuad`, `InOutQuad`, `InCubic`, `OutCubic`, `InOutCubic`, `InQuint`, `OutQuint`, `InOutQuint`, `InExpo`, `OutExpo`, `InOutExpo`, `InBack(overshoot)`, `OutBack(overshoot)`, `InOutBack(overshoot)`, and more).

`Tween::new(&signal, target, duration_ms, easing)` interpolates any `Animatable` type (`f32`, `Color`, `Vec2`):

```rust
use acanthus_anim::{Easing, Tween, start, tick};
use acanthus_core::Signal;

let opacity = Signal::new(0.0f32);
let _handle = start(Tween::new(&opacity, 1.0, 250, Easing::OutQuint));
tick(0.125);
assert!(opacity.get_untracked() > 0.5);
```

Dropping the returned `Handle` stops the animation immediately. Under `acanthus-wayland`, animations advance automatically on Wayland frame callbacks (`FrameClock`) instead of busy timers; unit tests step deterministically with `acanthus_anim::tick(dt_secs)`.

## Springs and smoothed motion

- **`Spring` (`SpringParams { spring, damping, mass, epsilon, max_velocity }`).** Steps in fixed 16 ms increments matching Qt Quick's `SpringAnimation` integrator so retargeting preserves velocity and settles identically across refresh rates.
- **`Smoothed`.** Port of Qt's `SmoothedAnimation` (velocity- or duration-based quadratic ease-in/out that splices smoothly onto the current velocity on retarget). Used by `ListView` highlights.

## Combinators

Compose animations into timelines with:

- `Sequential` — runs child animations one after another.
- `Parallel` — runs child animations concurrently and finishes when all finish.
- `Pause` — waits a fixed duration (for example, a hover delay before showing a tooltip).
- `Loop` — repeats an inner animation indefinitely (used by indeterminate `ProgressBar`, `Spinner`, and `WaveSeek`).

## `Keep` and `Animated<T>`

`Keep` is an ownership bag attached to a node (`node.keep(keep)`) or module that ties derived signals, effects, and running animations to the node's lifetime:

```rust
use acanthus_anim::{Easing, Keep};
use acanthus_core::Signal;

let hovered = Signal::new(false);
let mut keep = Keep::default();
let target = {
    let hovered = hovered.clone();
    keep.derive(move || if hovered.get() { 1.06f32 } else { 1.0 })
};
let scale = keep.ease(&target, 150, Easing::OutCubic);
```

`keep.spring(&target, params)` drives a spring-following signal the same way, and `keep.alpha(&color, &opacity)` derives a faded colour. `Animated::new_from` lets a newly built node continue smoothly from an earlier animated value — used by `acanthus_markup::Hot` so mid-flight `Behavior` animations survive hot reload without snapping.

## Declarative `Node::animate` (`Behavior on`)

Instead of wiring `Keep::ease` manually for standard visual properties, call `Node::animate(prop, motion)` on any node:

```rust
use acanthus_anim::Easing;
use acanthus_scene::{Motion, Node, Prop};

let panel = Node::rect()
    .opacity(&visible_alpha)
    .animate(Prop::Opacity, Motion::tween(200, Easing::OutCubic));
```

Supported `Prop` variants: `X`, `Y`, `Width`, `Height`, `Opacity`, `Scale`, `Rotation`, `Color`, `Radius`, `BorderWidth`, and `BorderColor`. In `.acn` markup, `Behavior on opacity { Tween { duration: 200; easing: "OutCubic" } }` and `Behavior on x { Spring { spring: 3.0; damping: 0.25 } }` compile to the exact same `Node::animate` call.

`Prop::animator_eligible()` identifies the five render-only properties (`X`, `Y`, `Scale`, `Rotation`, `Opacity`) that require no relayout.

## Reduced motion

`acanthus_anim::set_reduced_motion(true)` (automatically synced from the desktop portal via `PortalSettings`, `SettingKeys::reduced_motion`, or `acanthus run --reduced-motion`) collapses tween durations to `0 ms` and rests looping decorative animations (`ProgressBar` indeterminate sweep, `Spinner`, `WaveSeek`) while preserving final state transitions. Standard duration tokens live in `acanthus_runtime::Tokens` (`FAST`, `BASE`, `SLOW`).

## Render-thread animation tracks (`RenderTrackThread`)

`acanthus_scene::tracks` provides `Send` animation tracks (`RenderTrack::tween`, `RenderTrack::spring`) over `AnimatorProp` (`X`, `Y`, `Scale`, `Rotation`, `Opacity`, `Uniform`, `ScrollOffset`) with the exact same Qt easing curves and 16 ms spring stepping:

- `RenderTrackThread::spawn(frame_interval)` advances submitted tracks on a dedicated worker thread and records `FrameRecord` / `TrackSample` batches independently of the UI thread.
- `apply_track_override(primitives, range, prop, value)` patches a display-list slice in place without rebuilding the scene.
- When all tracks complete, `RenderTrackThread` parks on a `Condvar` with **0 wakeups** and 0 % CPU until a new track is submitted.
