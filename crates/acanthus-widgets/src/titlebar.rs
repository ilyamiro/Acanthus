//! Client-side window title bar widget for toplevel windows using `Decorations::Client`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use acanthus_anim::Keep;
use acanthus_core::{Color, Signal};
use acanthus_scene::{Anchors, CursorShape, MouseArea, MouseButton, Node, NodeId, PointerPhase, Scene};

use crate::component::{Component, Prop, PropSpec, Props};

const BUTTON_SIZE: f32 = 24.0;
const BUTTON_GAP: f32 = 6.0;
const HORIZONTAL_PAD: f32 = 12.0;
const DOUBLE_CLICK_MS: u64 = 400;

/// Window action emitted by [`title_bar`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBarAction {
    /// Start an interactive compositor move (`WindowCommand::Move`).
    Move,
    /// Toggle between maximized and restored (`WindowCommand::Maximize` / `Unmaximize`).
    ToggleMaximize,
    /// Minimize the window (`WindowCommand::Minimize`).
    Minimize,
    /// Request closing the window (`WindowCommand::Close`).
    Close,
}

/// Theme tokens used to draw a client-side title bar.
#[derive(Clone)]
pub struct TitleBarTokens {
    /// Font family for the window title and button glyphs.
    pub font_family: Signal<String>,
    /// Title bar background fill.
    pub fill: Signal<Color>,
    /// Title text and icon colour.
    pub text: Signal<Color>,
    /// Button idle background fill.
    pub muted: Signal<Color>,
    /// Bottom separator border colour.
    pub border: Signal<Color>,
    /// Hover colour for the close button.
    pub danger: Signal<Color>,
}

/// Configuration for [`title_bar`].
pub struct TitleBarSpec {
    /// Window title displayed in the bar.
    pub title: Signal<String>,
    /// Width of the bar (typically bound to window width).
    pub width: Signal<f32>,
    /// Height of the bar in logical pixels.
    pub height: f32,
    /// Whether the window is currently maximized (switches the maximize glyph).
    pub maximized: Signal<bool>,
    /// Theme tokens.
    pub tokens: TitleBarTokens,
    /// Action callback fired when dragging, double-clicking, or pressing a window control button.
    pub on_action: Rc<RefCell<dyn FnMut(TitleBarAction)>>,
}

#[allow(clippy::too_many_arguments)]
fn control_button(
    scene: &mut Scene,
    parent: NodeId,
    keep: &mut Keep,
    x: &Signal<f32>,
    y: f32,
    glyph: Signal<String>,
    tokens: &TitleBarTokens,
    hover_fill: Signal<Color>,
    on_click: Rc<dyn Fn()>,
) -> NodeId {
    let area = MouseArea::new();
    let hovered = area.hovered();
    let area = area.on_click(move |button| {
        if button == MouseButton::Left {
            on_click();
        }
    });
    let fill = {
        let (hovered, idle, active) = (hovered, tokens.muted.clone(), hover_fill);
        keep.derive(move || if hovered.get() { active.get() } else { idle.get() })
    };
    let button = scene.add(
        parent,
        Node::rect()
            .x(x)
            .y(y)
            .width(BUTTON_SIZE)
            .height(BUTTON_SIZE)
            .radius(BUTTON_SIZE / 2.0)
            .color(&fill)
            .cursor(CursorShape::Pointer)
            .mouse(area),
    );
    scene.add(
        button,
        Node::text(&glyph)
            .font_family(&tokens.font_family)
            .font_size(12.0)
            .color(&tokens.text)
            .anchors(Anchors::center()),
    );
    button
}

/// Builds a client-side decoration title bar under `parent` and returns its root node.
pub fn title_bar(scene: &mut Scene, parent: NodeId, keep: &mut Keep, spec: TitleBarSpec) -> NodeId {
    let TitleBarSpec { title, width, height, maximized, tokens, on_action } = spec;
    let bar = scene.add(parent, Node::rect().width(&width).height(height).color(&tokens.fill));
    let buttons_width = BUTTON_SIZE * 3.0 + BUTTON_GAP * 2.0 + HORIZONTAL_PAD;
    let drag_width = {
        let width = width.clone();
        keep.derive(move || (width.get() - buttons_width).max(0.0))
    };
    let mut last_press: Option<Instant> = None;
    let drag_cb = on_action.clone();
    let drag_region = scene.add(
        bar,
        Node::item().x(0.0).y(0.0).width(&drag_width).height(height).cursor(CursorShape::Grab).on_pointer(
            move |event| {
                if event.phase == PointerPhase::Press {
                    let now = Instant::now();
                    let is_double = last_press
                        .is_some_and(|prev| now.duration_since(prev) <= Duration::from_millis(DOUBLE_CLICK_MS));
                    if is_double {
                        last_press = None;
                        (drag_cb.borrow_mut())(TitleBarAction::ToggleMaximize);
                    } else {
                        last_press = Some(now);
                        (drag_cb.borrow_mut())(TitleBarAction::Move);
                    }
                }
            },
        ),
    );
    scene.add(
        drag_region,
        Node::text(&title)
            .font_family(&tokens.font_family)
            .font_size(13.0)
            .color(&tokens.text)
            .x(HORIZONTAL_PAD)
            .anchors(Anchors { v_center: true, ..Anchors::default() }),
    );

    let button_y = ((height - BUTTON_SIZE) / 2.0).max(0.0);
    let min_x = {
        let width = width.clone();
        keep.derive(move || (width.get() - HORIZONTAL_PAD - BUTTON_SIZE * 3.0 - BUTTON_GAP * 2.0).max(0.0))
    };
    let max_x = {
        let width = width.clone();
        keep.derive(move || (width.get() - HORIZONTAL_PAD - BUTTON_SIZE * 2.0 - BUTTON_GAP).max(0.0))
    };
    let close_x = {
        let width = width.clone();
        keep.derive(move || (width.get() - HORIZONTAL_PAD - BUTTON_SIZE).max(0.0))
    };
    let max_glyph = keep.derive(move || if maximized.get() { "❐".to_owned() } else { "□".to_owned() });
    let hover_neutral = keep.alpha(&tokens.text, 0.16);
    let min_action = on_action.clone();
    control_button(
        scene,
        bar,
        keep,
        &min_x,
        button_y,
        Signal::new("─".to_owned()),
        &tokens,
        hover_neutral.clone(),
        Rc::new(move || (min_action.borrow_mut())(TitleBarAction::Minimize)),
    );
    let max_action = on_action.clone();
    control_button(
        scene,
        bar,
        keep,
        &max_x,
        button_y,
        max_glyph,
        &tokens,
        hover_neutral,
        Rc::new(move || (max_action.borrow_mut())(TitleBarAction::ToggleMaximize)),
    );
    let close_action = on_action;
    control_button(
        scene,
        bar,
        keep,
        &close_x,
        button_y,
        Signal::new("×".to_owned()),
        &tokens,
        tokens.danger.clone(),
        Rc::new(move || (close_action.borrow_mut())(TitleBarAction::Close)),
    );
    scene.add(bar, Node::rect().x(0.0).y((height - 1.0).max(0.0)).width(&width).height(1.0).color(&tokens.border));
    bar
}

/// Client-side title bar as a [`Component`] named `TitleBar`.
pub struct TitleBarComponent;

impl Component for TitleBarComponent {
    fn name(&self) -> &'static str {
        "TitleBar"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = &[
            PropSpec::text("title", || Prop::text("")),
            PropSpec::number("width", || Prop::number(480.0)),
            PropSpec::number("height", || Prop::number(36.0)),
            PropSpec::bool("maximized", || Prop::bool(false)),
            PropSpec::text("font_family", || Prop::text("")),
            PropSpec::themed("fill", "mantle"),
            PropSpec::themed("text_color", "text"),
            PropSpec::themed("muted", "surface0"),
            PropSpec::themed("border", "surface1"),
            PropSpec::themed("danger", "red"),
            PropSpec::event("on_move"),
            PropSpec::event("on_minimize"),
            PropSpec::event("on_maximize"),
            PropSpec::event("on_close"),
        ];
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        let on_move = props.event("on_move");
        let on_minimize = props.event("on_minimize");
        let on_maximize = props.event("on_maximize");
        let on_close = props.event("on_close");
        let on_action: Rc<RefCell<dyn FnMut(TitleBarAction)>> = Rc::new(RefCell::new(move |action| match action {
            TitleBarAction::Move => on_move(),
            TitleBarAction::Minimize => on_minimize(),
            TitleBarAction::ToggleMaximize => on_maximize(),
            TitleBarAction::Close => on_close(),
        }));
        let mut keep = Keep::default();
        let node = title_bar(
            scene,
            parent,
            &mut keep,
            TitleBarSpec {
                title: props.text("title"),
                width: props.number("width"),
                height: props.number("height").get_untracked(),
                maximized: props.bool("maximized"),
                tokens: TitleBarTokens {
                    font_family: props.text("font_family"),
                    fill: props.color("fill"),
                    text: props.color("text_color"),
                    muted: props.color("muted"),
                    border: props.color("border"),
                    danger: props.color("danger"),
                },
                on_action,
            },
        );
        if let Some(root) = scene.get_mut(node) {
            root.keep(keep);
        }
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::Registry;
    use acanthus_core::Vec2;
    use acanthus_scene::Fonts;

    #[test]
    fn title_bar_emits_move_maximize_minimize_and_close_actions() {
        let mut registry = Registry::new();
        registry.register(TitleBarComponent);
        let events: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
        let push = |label: &'static str, log: &Rc<RefCell<Vec<&'static str>>>| {
            let log = log.clone();
            Prop::Event(Rc::new(move || log.borrow_mut().push(label)))
        };
        let mut given: Vec<(String, Prop)> = ["fill", "text_color", "muted", "border", "danger"]
            .map(|name| (name.to_owned(), Prop::color(Color::hex(0x223344))))
            .to_vec();
        given.push(("title".to_owned(), Prop::text("Document")));
        given.push(("width".to_owned(), Prop::number(300.0)));
        given.push(("height".to_owned(), Prop::number(36.0)));
        given.push(("on_move".to_owned(), push("move", &events)));
        given.push(("on_minimize".to_owned(), push("min", &events)));
        given.push(("on_maximize".to_owned(), push("max", &events)));
        given.push(("on_close".to_owned(), push("close", &events)));

        let mut scene = Scene::new(Fonts::new());
        let root = scene.root();
        registry.build("TitleBar", &mut scene, root, given).unwrap();
        scene.set_viewport(Vec2::new(300.0, 100.0), 1.0);
        scene.frame();

        scene.pointer_motion(Vec2::new(40.0, 18.0));
        scene.pointer_button(MouseButton::Left, true);
        scene.pointer_button(MouseButton::Left, false);
        assert_eq!(*events.borrow(), vec!["move"]);

        let min_pos = Vec2::new(300.0 - 12.0 - 24.0 * 3.0 - 12.0 + 12.0, 18.0);
        scene.pointer_motion(min_pos);
        scene.pointer_button(MouseButton::Left, true);
        scene.pointer_button(MouseButton::Left, false);

        let max_pos = Vec2::new(300.0 - 12.0 - 24.0 * 2.0 - 6.0 + 12.0, 18.0);
        scene.pointer_motion(max_pos);
        scene.pointer_button(MouseButton::Left, true);
        scene.pointer_button(MouseButton::Left, false);

        let close_pos = Vec2::new(300.0 - 12.0 - 12.0, 18.0);
        scene.pointer_motion(close_pos);
        scene.pointer_button(MouseButton::Left, true);
        scene.pointer_button(MouseButton::Left, false);

        assert_eq!(*events.borrow(), vec!["move", "min", "max", "close"]);
    }
}
