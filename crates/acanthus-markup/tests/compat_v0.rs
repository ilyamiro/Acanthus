use std::cell::Cell;
use std::rc::Rc;

use acanthus_core::Vec2;
use acanthus_markup::{Functions, Scope, VERSION, Value, build, parse, parse_all};
use acanthus_runtime::Theme;
use acanthus_scene::{Fonts, MouseButton, Scene};
use acanthus_widgets::standard_registry;

struct Empty;

impl Scope for Empty {
    fn roots(&self) -> Vec<String> {
        vec!["flag".into(), "items".into()]
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        match path {
            [k] if k == "flag" => Some(Value::Bool(true)),
            [k] if k == "items" => Some(Value::List(vec![Value::Text("a".into()), Value::Text("b".into())])),
            _ => None,
        }
    }
}

fn check_compiles(src: &str) {
    let theme = Theme::new();
    let tokens = theme.tokens;
    let registry =
        standard_registry().with_colors(move |role| theme.role(role)).with_scales(move |scale| tokens.scale(scale));
    let mut functions = Functions::standard();
    functions.register("log", 1..=1, |_| Ok(Value::Null));
    let doc = parse_all(src).unwrap_or_else(|e| panic!("parse failed: {e:?}"));
    let mut scene = Scene::new(Fonts::new());
    let root = scene.root();
    build(&doc, &registry, Rc::new(functions), Rc::new(Empty), &mut scene, root)
        .unwrap_or_else(|e| panic!("build failed: {e:?}"));
}

#[test]
fn version_header_contract_is_enforced() {
    assert_eq!(VERSION, 0);
    assert_eq!(parse("Item {}").unwrap().version, 0);
    assert_eq!(parse("acn 0\nItem {}").unwrap().version, 0);
    let err = parse("acn 1\nItem {}").unwrap_err();
    assert!(err.message.contains("supports acn 0") && err.message.contains("acn 1"));
    assert!(parse("acn 99\nItem {}").is_err());
    assert!(parse("acn -1\nItem {}").is_err());
    assert!(parse("acn 0.5\nItem {}").is_err());
}

#[test]
fn v0_golden_corpus_parses_and_compiles() {
    let src = r#"acn 0
Column {
    id: root_col
    property ratio: clamp(min(0.8, max(0.2, 0.5)), 0, 1)
    property title: "v" + (flag ? "0" : "x") + " " + fmt_time(65)
    spacing: round(abs(-7.6)) + floor(1.9) - ceil(0.1)
    Rect {
        id: swatch
        width: 120
        height: 40
        color: mix(#123, #11223344, 0.5)
        opacity: (true && !false) || (1 == 2) ? 1.0 : 0.0
        Behavior on opacity { Tween { duration: 150; easing: "OutCubic" } }
        Behavior on width { Spring { spring: 4; damping: 0.4; mass: 1; epsilon: 0.01; max_velocity: 200 } }
    }
    Slider {
        id: vol
        width: 200
        value: ratio
        on_moved: log(value)
    }
    Tabs {
        labels: ["One", "Two"]
        Text { text: title }
        Text { text: items[0] }
    }
    Dialog {
        buttons: ["Ok"]
        Text { text: "body" }
    }
    Repeater {
        count: 2
        Text { id: item; text: "n" }
    }
    Repeater {
        count: len(items)
        Text { text: items[index] }
    }
}
"#;
    check_compiles(src);
}

#[test]
fn standard_v0_vocabulary_stays_present() {
    let registry = standard_registry();
    for name in [
        "Item",
        "Rect",
        "Text",
        "Column",
        "Row",
        "Slider",
        "Toggle",
        "Switch",
        "IconButton",
        "PopupFrame",
        "Tabs",
        "Dialog",
        "Menu",
        "Dropdown",
        "TextArea",
        "Checkbox",
        "RadioGroup",
        "ProgressBar",
        "Spinner",
    ] {
        assert!(registry.get(name).is_some(), "missing standard component `{name}`");
    }
    let standard = Functions::standard();
    let funcs = standard.names();
    for name in ["min", "max", "clamp", "abs", "round", "floor", "ceil", "mix", "len", "fmt_time"] {
        assert!(funcs.contains(&name), "missing standard function `{name}`");
    }
}

#[test]
fn markup_draggable_rect_updates_reactive_coordinates_and_fires_handler() {
    let theme = Theme::new();
    let tokens = theme.tokens;
    let registry =
        standard_registry().with_colors(move |role| theme.role(role)).with_scales(move |scale| tokens.scale(scale));
    let dragged = Rc::new(Cell::new(0));
    let sink = dragged.clone();
    let mut functions = Functions::standard();
    functions.register("mark", 0..=0, move |_| {
        sink.set(sink.get() + 1);
        Ok(Value::Null)
    });
    let doc = parse_all(
        r#"acn 0
Rect {
    id: handle
    x: 10
    y: 15
    width: 40
    height: 40
    draggable: true
    drag_axis: "x"
    on_drag: mark()
}
"#,
    )
    .unwrap();
    let mut scene = Scene::new(Fonts::new());
    let root = scene.root();
    let built = build(&doc, &registry, Rc::new(functions), Rc::new(Empty), &mut scene, root).unwrap();
    scene.set_viewport(Vec2::new(200.0, 200.0), 1.0);
    scene.frame();
    scene.pointer_motion_at(Vec2::new(20.0, 25.0), 0.0);
    scene.pointer_button_at(MouseButton::Left, true, 0.0);
    scene.pointer_motion_at(Vec2::new(50.0, 80.0), 0.016);
    scene.pointer_button_at(MouseButton::Left, false, 0.032);
    scene.frame();
    assert_eq!(built.prop("handle", "x"), Some(Value::Number(40.0)));
    assert_eq!(built.prop("handle", "y"), Some(Value::Number(15.0)));
    assert!(dragged.get() >= 1);
}
