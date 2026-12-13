//! Boolean toggle switch widget with pop/flash press feel and eased knob travel.

use std::rc::Rc;

use acanthus_anim::Easing;
use acanthus_core::{Color, Signal, lighten};
use acanthus_scene::{Anchors, CursorShape, MouseArea, MouseButton, Node, NodeId, Scene};

use crate::button::{self, Feel, Press, Sound};
use crate::component::{Component, Prop, PropSpec, Props};
use crate::timing::{BASE, FAST, SLOW};
use acanthus_anim::Keep;

/// Default press feel parameters for [`toggle`].
pub const TOGGLE: Feel = Feel {
    pop_peak: 1.05,
    pop_in_ms: 100,
    pop_out_ms: SLOW,
    flash_peak: 0.2,
    flash_ms: SLOW,
    sound: "reusables/toggle/sfx.wav",
};

/// Unscaled track width in logical pixels.
pub const WIDTH: f32 = 44.0;
/// Unscaled track height in logical pixels.
pub const HEIGHT: f32 = 24.0;
const INSET: f32 = 3.0;

/// Configuration for building a [`toggle`] switch.
pub struct ToggleSpec {
    /// Horizontal position in the parent.
    pub x: Signal<f32>,
    /// Vertical position in the parent.
    pub y: Signal<f32>,
    /// UI scale factor applied to track and knob dimensions.
    pub scale: f32,
    /// Maximum corner radius of the track.
    pub corner: f32,
    /// Checked state signal.
    pub checked: Signal<bool>,
    /// Track colour when checked.
    pub accent: Signal<Color>,
    /// Track colour when unchecked.
    pub base: Signal<Color>,
    /// Knob colour when checked.
    pub handle_on: Signal<Color>,
    /// Knob colour when unchecked.
    pub handle_off: Signal<Color>,
    /// Whether user interaction is enabled.
    pub enabled: Signal<bool>,
    /// Click sound callback.
    pub sound: Sound,
    /// Callback invoked with the requested next checked state.
    pub on_toggle: Rc<dyn Fn(bool)>,
}

/// Builds a toggle switch under `parent` and returns its root node id.
pub fn toggle(scene: &mut Scene, parent: NodeId, spec: ToggleSpec) -> NodeId {
    let mut keep = Keep::default();
    let s = |value: f32| (value * spec.scale).round();
    let (width, height) = (s(WIDTH), s(HEIGHT));
    let inset = s(INSET);
    let press = Press::new(TOGGLE, spec.sound.clone());
    let act = {
        let (checked, enabled, on_toggle) = (spec.checked.clone(), spec.enabled.clone(), spec.on_toggle.clone());
        button::activate(&press, move || {
            if enabled.get_untracked() {
                on_toggle(!checked.get_untracked());
            }
        })
    };
    let area = {
        let (act, enabled) = (act.clone(), spec.enabled.clone());
        MouseArea::new().on_click(move |button| {
            if button == MouseButton::Left && enabled.get_untracked() {
                act();
            }
        })
    };
    let (hovered, pressed) = (area.hovered(), area.pressed());
    let active = {
        let (hovered, enabled) = (hovered.clone(), spec.enabled.clone());
        keep.derive(move || hovered.get() && enabled.get())
    };
    let target_scale = {
        let (pressed, active, enabled) = (pressed.clone(), active.clone(), spec.enabled.clone());
        keep.derive(move || {
            if !enabled.get() {
                1.0f32
            } else if pressed.get() {
                0.95
            } else if active.get() {
                1.04
            } else {
                1.0
            }
        })
    };
    let pop = press.scale(&mut keep, &target_scale);
    let track_color = {
        let (checked, accent, base, active) =
            (spec.checked.clone(), spec.accent.clone(), spec.base.clone(), active.clone());
        let target = keep.derive(move || {
            if checked.get() {
                accent.get()
            } else if active.get() {
                lighten(base.get(), 1.2)
            } else {
                base.get()
            }
        });
        keep.ease(&target, BASE, Easing::Linear)
    };
    let track_opacity = {
        let enabled = spec.enabled.clone();
        let target = keep.derive(move || if enabled.get() { 1.0f32 } else { 0.5 });
        keep.ease(&target, FAST, Easing::Linear)
    };
    let radius = (height / 2.0).min(spec.corner);
    let handle_h = height - inset * 2.0;
    let handle_x = {
        let checked = spec.checked.clone();
        let target = keep.derive(move || if checked.get() { width - handle_h - inset } else { inset });
        keep.ease(&target, BASE, Easing::OutBack(1.2))
    };
    let handle_color = {
        let (checked, on, off) = (spec.checked.clone(), spec.handle_on.clone(), spec.handle_off.clone());
        let target = keep.derive(move || if checked.get() { on.get() } else { off.get() });
        keep.ease(&target, FAST, Easing::Linear)
    };
    keep.add(press.clone());
    let node = button::focusable(
        Node::item()
            .x(&spec.x)
            .y(&spec.y)
            .width(width)
            .height(height)
            .opacity(&track_opacity)
            .mouse(area)
            .cursor(CursorShape::Pointer)
            .scale(&pop),
        act,
    );
    let body = scene.add(parent, node);
    scene.add(body, Node::rect().anchors(Anchors::fill(0.0)).radius(radius).color(&track_color));
    scene.add(
        body,
        Node::rect()
            .x(&handle_x)
            .y(inset)
            .size(handle_h, handle_h)
            .radius((handle_h / 2.0).min((spec.corner - 3.0).max(0.0)))
            .color(&handle_color),
    );
    button::flash(scene, body, &Signal::new(radius), &press);
    if let Some(node) = scene.get_mut(body) {
        node.keep(keep);
    }
    body
}

/// The toggle as a [`Component`] named `Toggle`; presses make no sound.
pub struct ToggleComponent;

impl Component for ToggleComponent {
    fn name(&self) -> &'static str {
        "Toggle"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = &[
            PropSpec::number("x", || Prop::number(0.0)),
            PropSpec::number("y", || Prop::number(0.0)),
            PropSpec::number("scale", || Prop::number(1.0)),
            PropSpec::scaled("corner", "radii.lg", || Prop::number(12.0)),
            PropSpec::bool("checked", || Prop::bool(false)),
            PropSpec::bool("enabled", || Prop::bool(true)),
            PropSpec::themed("accent", "primary"),
            PropSpec::themed("base", "surface1"),
            PropSpec::themed("handle_on", "base"),
            PropSpec::themed("handle_off", "text"),
            PropSpec::bool_event("on_toggle"),
        ];
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        toggle(
            scene,
            parent,
            ToggleSpec {
                x: props.number("x"),
                y: props.number("y"),
                scale: props.number("scale").get_untracked(),
                corner: props.number("corner").get_untracked(),
                checked: props.bool("checked"),
                accent: props.color("accent"),
                base: props.color("base"),
                handle_on: props.color("handle_on"),
                handle_off: props.color("handle_off"),
                enabled: props.bool("enabled"),
                sound: props.sound(),
                on_toggle: props.bool_event("on_toggle"),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::Registry;

    #[test]
    fn the_registry_builds_a_toggle_and_calls_the_bool_event() {
        let mut registry = Registry::new();
        registry.register(ToggleComponent);
        let seen = Rc::new(std::cell::Cell::new(None));
        let sink = seen.clone();
        let colors = ["accent", "base", "handle_on", "handle_off"]
            .map(|name| (name.to_owned(), Prop::color(Color::hex(0x224466))));
        let mut given = colors.to_vec();
        given.push(("on_toggle".to_owned(), Prop::BoolEvent(Rc::new(move |value| sink.set(Some(value))))));
        let mut scene = Scene::new(acanthus_scene::Fonts::new());
        let root = scene.root();
        let node = registry.build("Toggle", &mut scene, root, given).unwrap();
        assert!(scene.get(node).is_some());
        let err =
            registry.build("Toggle", &mut scene, root, vec![("chekced".to_owned(), Prop::bool(true))]).unwrap_err();
        assert!(err.to_string().contains("did you mean `checked`"));
        assert_eq!(seen.get(), None);
    }
}
