# Writing a widget

`acanthus-widgets` provides the theme-driven widget library and the `Component` contract shared between Rust builders, `.acn` markup, the language server, editor grammar generators, and native plugins.

## Design principles

1. **Tokens, not application themes.** `acanthus-widgets` never depends on `acanthus-runtime` or any application settings. Widgets accept explicit `Spec` structs with reactive `Signal`s, while their `Component` adapters declare colour and scale defaults via `PropSpec::themed` and `PropSpec::scaled`.
2. **Same builder for Rust and `.acn`.** Every widget exposes a plain Rust builder function (`toggle(scene, parent, ToggleSpec { ... })`) and a thin `Component` wrapper (`ToggleComponent`) that reads `Props` and calls that exact builder.
3. **Reduced-motion and i18n friendly.** Durations come from `acanthus_widgets::timing` (`FAST`, `BASE`, `SLOW`) so reduced motion works automatically. User-visible labels are parameters, never hard-coded English literals.

## The `Component` contract

Implement `acanthus_widgets::component::Component` to expose a widget to `Registry` and `.acn`:

```rust
use acanthus_scene::{Node, NodeId, Scene};
use acanthus_widgets::component::{Component, Prop, PropSpec, Props};

pub struct BadgeComponent;

impl Component for BadgeComponent {
    fn name(&self) -> &'static str {
        "Badge"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = &[
            PropSpec::text("label", || Prop::text("")),
            PropSpec::themed("fill", "surface1"),
            PropSpec::themed("text_color", "text"),
            PropSpec::scaled("radius", "radii.sm", || Prop::number(6.0)),
        ];
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        let card = scene.add(
            parent,
            Node::rect()
                .color(props.color("fill"))
                .radius(props.number("radius")),
        );
        scene.add(card, Node::text(props.text("label")).color(props.color("text_color")));
        card
    }
}
```

### Property kinds (`PropSpec`)

- Value props: `number`, `text`, `bool`, `color`, `index`, `text_slots` (`TextList`), `number_list` (`NumberList`).
- Token-defaulted props: `PropSpec::themed(name, role)` resolves via `Registry::with_colors(|role| theme.role(role))`; `PropSpec::scaled(name, scale_key, fallback)` resolves via `Registry::with_scales(|key| tokens.scale(key))`.
- Event props: `event("on_click")`, `bool_event("on_toggle")`, `number_event("on_moved")`, `index_event("on_select")`, `text_event("on_change")`.
- Presence check: `props.is_given("width")` distinguishes an explicitly passed prop from a default.

### Multi-slot containers (`Component::slots`)

By default, children declared inside a component in `.acn` are mounted under the `NodeId` returned by `build`. Containers that distribute children into specific sub-nodes override `Component::slots(&self, scene, root) -> Vec<NodeId>`:

- `Tabs` routes child `i` into tab panel `i`.
- `Dialog` routes children into the body column between the message and action buttons.
- `PopupFrame` mounts children directly inside the morphing card root.

## Standard registry inventory

`acanthus_widgets::standard_registry()` registers 31 built-in components in sorted order:

- **Scene primitives:** `Item`, `Rect`, `Text`, `Column`, `Row`.
- **Inputs and controls:** `IconButton`, `Toggle`, `Switch`, `Checkbox`, `RadioGroup`, `Slider`, `NumberSelector`, `TimeSelector`, `SearchField`, `TextArea`, `Dropdown`, `Menu`.
- **Containers and overlays:** `PopupFrame`, `Dialog`, `Tabs`, `Tooltip`, `ScrollBar`.
- **Data, media and indicators:** `ProgressBar`, `Spinner`, `Chart`, `Sparkline`, `WaveSeek`, `FluidWave`, `Marquee`, `Video`, `WallpaperBlur`.

Register custom application or plugin widgets on a cloned `Registry` (`registry.register(MyWidget)`), and every tool (`acanthus_markup::build`, `acanthus lsp`, `acanthus grammar`, `acanthus complete`) automatically gains type checking, did-you-mean diagnostics, completions, and syntax highlighting for the new widget.

## Testing widgets

Test widgets in `Scene` at the exact pixel coordinates users interact with:

1. Construct a `Scene::new(Fonts::new())`, call `set_viewport`, build the widget (or `registry.build(...)`), and call `scene.frame()`.
2. Drive pointer moves, clicks, wheel scrolls, and key events (`pointer_motion_at`, `pointer_button_at`, `pointer_scroll`, `key_press`), stepping animations deterministically with `acanthus_anim::tick(dt)`.
3. Assert resulting signal state and `scene.geometry(node)`.
4. For visual regressions (shadows, canvas strokes, charts, waves), add a `Headless` pixel check that skips gracefully if no Vulkan adapter is present.
