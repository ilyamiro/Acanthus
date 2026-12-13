//! Scene primitives exposed through the component contract: `Item`, `Rect`, `Text`, `Column` and `Row`.

use acanthus_scene::{
    Anchors, CursorShape, DragAxis, DragHandler, Margins, MouseArea, MouseButton, Node, NodeId, Scene, WrapMode,
};

use crate::component::{Component, Prop, PropSpec, Props};

macro_rules! common_props {
    ($($extra:expr),* $(,)?) => {
        &[
            PropSpec::number("x", || Prop::number(0.0)),
            PropSpec::number("y", || Prop::number(0.0)),
            PropSpec::number("width", || Prop::number(0.0)),
            PropSpec::number("height", || Prop::number(0.0)),
            PropSpec::number("opacity", || Prop::number(1.0)),
            PropSpec::bool("visible", || Prop::bool(true)),
            PropSpec::number("scale", || Prop::number(1.0)),
            PropSpec::number("rotation", || Prop::number(0.0)),
            PropSpec::number("z", || Prop::number(0.0)),
            PropSpec::bool("clip", || Prop::bool(false)),
            PropSpec::bool("fill", || Prop::bool(false)),
            PropSpec::bool("center", || Prop::bool(false)),
            PropSpec::number("left", || Prop::number(0.0)),
            PropSpec::number("right", || Prop::number(0.0)),
            PropSpec::number("top", || Prop::number(0.0)),
            PropSpec::number("bottom", || Prop::number(0.0)),
            PropSpec::bool("h_center", || Prop::bool(false)),
            PropSpec::bool("v_center", || Prop::bool(false)),
            PropSpec::number("margin", || Prop::number(0.0)),
            PropSpec::bool("draggable", || Prop::bool(false)),
            PropSpec::text("drag_axis", || Prop::text("both")),
            PropSpec::event("on_click"),
            PropSpec::event("on_drag"),
            $($extra),*
        ]
    };
}

fn apply_common(mut node: Node, props: &Props) -> Node {
    let draggable = props.bool("draggable").get_untracked();
    if props.is_given("x") || draggable {
        node = node.x(props.number("x"));
    }
    if props.is_given("y") || draggable {
        node = node.y(props.number("y"));
    }
    if props.is_given("width") {
        node = node.width(props.number("width"));
    }
    if props.is_given("height") {
        node = node.height(props.number("height"));
    }
    if props.is_given("opacity") {
        node = node.opacity(props.number("opacity"));
    }
    if props.is_given("visible") {
        node = node.visible(props.bool("visible"));
    }
    if props.is_given("scale") {
        node = node.scale(props.number("scale"));
    }
    if props.is_given("rotation") {
        node = node.rotation(props.number("rotation"));
    }
    if props.is_given("z") {
        node = node.z(props.number("z"));
    }
    if props.is_given("clip") {
        node = node.clip(props.bool("clip"));
    }
    let fill = props.bool("fill").get_untracked();
    let center = props.bool("center").get_untracked();
    let h_center = props.bool("h_center").get_untracked();
    let v_center = props.bool("v_center").get_untracked();
    let has_edge = ["left", "right", "top", "bottom"].iter().any(|name| props.is_given(name));
    if fill || center || h_center || v_center || has_edge {
        let mut anchors = if fill {
            Anchors::fill(0.0)
        } else if center {
            Anchors::center()
        } else {
            Anchors::default()
        };
        if props.is_given("left") {
            anchors.left = Some(props.number("left").get_untracked());
        }
        if props.is_given("right") {
            anchors.right = Some(props.number("right").get_untracked());
        }
        if props.is_given("top") {
            anchors.top = Some(props.number("top").get_untracked());
        }
        if props.is_given("bottom") {
            anchors.bottom = Some(props.number("bottom").get_untracked());
        }
        if h_center {
            anchors.h_center = true;
        }
        if v_center {
            anchors.v_center = true;
        }
        node = node.anchors(anchors);
    }
    if props.is_given("margin") {
        node = node.margins(Margins::all(props.number("margin").get_untracked()));
    }
    if props.is_given("on_click") {
        let on_click = props.event("on_click");
        let area = MouseArea::new().on_click(move |button| {
            if button == MouseButton::Left {
                on_click();
            }
        });
        node = node.mouse(area).cursor(CursorShape::Pointer);
    }
    if draggable {
        let axis = match props.text("drag_axis").get_untracked().to_ascii_lowercase().as_str() {
            "x" => DragAxis::X,
            "y" => DragAxis::Y,
            _ => DragAxis::Both,
        };
        let mut handler = DragHandler::new(props.number("x"), props.number("y")).axis(axis);
        if props.is_given("on_drag") {
            let on_drag = props.event("on_drag");
            handler = handler.on_changed(move |_| on_drag());
        }
        node = node.drag_handler(handler);
    }
    node
}

/// An empty scene node as a [`Component`] named `Item`.
pub struct ItemComponent;

impl Component for ItemComponent {
    fn name(&self) -> &'static str {
        "Item"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = common_props!();
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        scene.add(parent, apply_common(Node::item(), props))
    }
}

/// A filled rectangle as a [`Component`] named `Rect`.
pub struct RectComponent;

impl Component for RectComponent {
    fn name(&self) -> &'static str {
        "Rect"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = common_props!(
            PropSpec::themed("color", "base"),
            PropSpec::scaled("radius", "radii.md", || Prop::number(0.0)),
            PropSpec::number("border_width", || Prop::number(0.0)),
            PropSpec::themed("border_color", "surface1"),
        );
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        let mut node = Node::rect().color(props.color("color"));
        if props.is_given("radius") {
            node = node.radius(props.number("radius"));
        }
        if props.is_given("border_width") {
            node = node.border(props.number("border_width"), props.color("border_color"));
        }
        scene.add(parent, apply_common(node, props))
    }
}

/// A text label as a [`Component`] named `Text`.
pub struct TextComponent;

impl Component for TextComponent {
    fn name(&self) -> &'static str {
        "Text"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = common_props!(
            PropSpec::text("text", || Prop::text("")),
            PropSpec::themed("color", "text"),
            PropSpec::text("font_family", || Prop::text("")),
            PropSpec::number("font_size", || Prop::number(14.0)),
            PropSpec::number("font_weight", || Prop::number(400.0)),
            PropSpec::bool("wrap", || Prop::bool(false)),
        );
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        let mut node = Node::text(props.text("text"))
            .color(props.color("color"))
            .font_family(props.text("font_family"))
            .font_size(props.number("font_size"));
        if props.is_given("font_weight") {
            node = node.font_weight(props.number("font_weight").get_untracked() as u16);
        }
        if props.bool("wrap").get_untracked() {
            node = node.wrap_mode(WrapMode::WordOrAnywhere);
        }
        scene.add(parent, apply_common(node, props))
    }
}

/// A vertical layout container as a [`Component`] named `Column`.
pub struct ColumnComponent;

impl Component for ColumnComponent {
    fn name(&self) -> &'static str {
        "Column"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = common_props!(PropSpec::scaled("spacing", "spacing.sm", || Prop::number(0.0)),);
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        let spacing = if props.is_given("spacing") { props.number("spacing").get_untracked() } else { 0.0 };
        scene.add(parent, apply_common(Node::column(spacing), props))
    }
}

/// A horizontal layout container as a [`Component`] named `Row`.
pub struct RowComponent;

impl Component for RowComponent {
    fn name(&self) -> &'static str {
        "Row"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = common_props!(PropSpec::scaled("spacing", "spacing.sm", || Prop::number(0.0)),);
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        let spacing = if props.is_given("spacing") { props.number("spacing").get_untracked() } else { 0.0 };
        scene.add(parent, apply_common(Node::row(spacing), props))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use acanthus_core::{Color, Vec2};
    use acanthus_scene::{Fonts, MouseButton};

    use super::*;
    use crate::component::Registry;

    #[test]
    fn primitives_build_layout_text_and_clicks() {
        let mut registry = Registry::new().with_colors(|_| Some(acanthus_core::Signal::new(Color::WHITE)));
        registry.register(ColumnComponent);
        registry.register(RowComponent);
        registry.register(RectComponent);
        registry.register(TextComponent);
        registry.register(ItemComponent);
        let clicks = Rc::new(Cell::new(0));
        let sink = clicks.clone();
        let mut scene = Scene::new(Fonts::new());
        let root = scene.root();
        let col = registry.build("Column", &mut scene, root, vec![("spacing".into(), Prop::number(8.0))]).unwrap();
        let box_node = registry
            .build(
                "Rect",
                &mut scene,
                col,
                vec![
                    ("width".into(), Prop::number(80.0)),
                    ("height".into(), Prop::number(30.0)),
                    ("on_click".into(), Prop::Event(Rc::new(move || sink.set(sink.get() + 1)))),
                ],
            )
            .unwrap();
        let label = registry.build("Text", &mut scene, col, vec![("text".into(), Prop::text("hi"))]).unwrap();
        scene.set_viewport(Vec2::new(200.0, 200.0), 1.0);
        scene.frame();
        assert_eq!(scene.geometry(box_node).unwrap().w, 80.0);
        assert!(scene.geometry(label).unwrap().y >= 38.0);
        scene.pointer_motion_at(Vec2::new(10.0, 10.0), 0.0);
        scene.pointer_button_at(MouseButton::Left, true, 0.0);
        scene.pointer_button_at(MouseButton::Left, false, 0.0);
        assert_eq!(clicks.get(), 1);
    }

    #[test]
    fn draggable_primitive_moves_along_configured_axis_and_fires_on_drag() {
        let mut registry = Registry::new().with_colors(|_| Some(acanthus_core::Signal::new(Color::WHITE)));
        registry.register(RectComponent);
        let drags = Rc::new(Cell::new(0));
        let sink = drags.clone();
        let x = acanthus_core::Signal::new(10.0);
        let y = acanthus_core::Signal::new(20.0);
        let mut scene = Scene::new(Fonts::new());
        let root = scene.root();
        let box_node = registry
            .build(
                "Rect",
                &mut scene,
                root,
                vec![
                    ("x".into(), Prop::Number(x.clone())),
                    ("y".into(), Prop::Number(y.clone())),
                    ("width".into(), Prop::number(40.0)),
                    ("height".into(), Prop::number(40.0)),
                    ("draggable".into(), Prop::bool(true)),
                    ("drag_axis".into(), Prop::text("x")),
                    ("on_drag".into(), Prop::Event(Rc::new(move || sink.set(sink.get() + 1)))),
                ],
            )
            .unwrap();
        scene.set_viewport(Vec2::new(200.0, 200.0), 1.0);
        scene.frame();
        scene.pointer_motion_at(Vec2::new(20.0, 30.0), 0.0);
        scene.pointer_button_at(MouseButton::Left, true, 0.0);
        scene.pointer_motion_at(Vec2::new(55.0, 90.0), 0.016);
        scene.pointer_button_at(MouseButton::Left, false, 0.032);
        scene.frame();
        assert_eq!(x.get_untracked(), 45.0);
        assert_eq!(y.get_untracked(), 20.0);
        assert_eq!(scene.geometry(box_node).unwrap().x, 45.0);
        assert!(drags.get() >= 1);
    }
}
