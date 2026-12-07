use std::cell::Cell;
use std::rc::Rc;

use acanthus_app::{Actions, Verb};
use acanthus_core::{Signal, Vec2};
use acanthus_markup::{Functions, Scope, Value, bind_actions, bind_i18n, build, parse};
use acanthus_runtime::{I18n, Theme};
use acanthus_scene::{Fonts, MouseButton, Scene};
use acanthus_widgets::standard_registry;

struct DimState {
    active: Signal<bool>,
    opacity: Signal<f64>,
    block_input: Signal<bool>,
}

impl Scope for DimState {
    fn roots(&self) -> Vec<String> {
        vec!["dim".to_owned()]
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        match path {
            [r, f] if r == "dim" => match f.as_str() {
                "active" => Some(Value::Bool(self.active.get())),
                "opacity" => Some(Value::Number(self.opacity.get())),
                "block_input" => Some(Value::Bool(self.block_input.get())),
                _ => None,
            },
            _ => None,
        }
    }
}

const DIM_ACN: &str = r#"acn 0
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
"#;

struct AutohideState {
    autohide: Signal<bool>,
    autohide_timeout: Signal<f64>,
}

impl Scope for AutohideState {
    fn roots(&self) -> Vec<String> {
        vec!["tab".to_owned()]
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        match path {
            [r, f] if r == "tab" => match f.as_str() {
                "autohide" => Some(Value::Bool(self.autohide.get())),
                "autohide_timeout" => Some(Value::Number(self.autohide_timeout.get())),
                _ => None,
            },
            _ => None,
        }
    }
}

const BAR_AUTOHIDE_ACN: &str = r#"acn 0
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
"#;

fn themed_registry() -> acanthus_widgets::component::Registry {
    let theme = Theme::new();
    let tokens = theme.tokens;
    standard_registry().with_colors(move |role| theme.role(role)).with_scales(move |scale| tokens.scale(scale))
}

#[test]
fn ported_dim_overlay_tweens_opacity_and_filters_clicks_by_block_input() {
    let state =
        Rc::new(DimState { active: Signal::new(false), opacity: Signal::new(0.5), block_input: Signal::new(false) });
    let actions = Actions::new("overlay");
    let clicks = Rc::new(Cell::new(0u32));
    {
        let clicks = clicks.clone();
        actions.register(&["dim_click"], None, move |_, _| clicks.set(clicks.get() + 1), || {});
    }
    let mut functions = Functions::standard();
    bind_actions(&mut functions, &actions);

    let doc = parse(DIM_ACN).expect("dim.acn should parse");
    let mut scene = Scene::new(Fonts::new());
    scene.set_viewport(Vec2::new(400.0, 300.0), 1.0);
    let root = scene.root();
    let built = build(&doc, &themed_registry(), Rc::new(functions), state.clone(), &mut scene, root)
        .expect("dim.acn should compile");
    scene.frame();

    let dim_node = built.ids["dim_rect"];
    assert_eq!(scene.get(dim_node).unwrap().opacity.get_untracked(), 0.0);

    state.active.set(true);
    scene.frame();
    acanthus_anim::tick(0.125);
    scene.frame();
    let mid = scene.get(dim_node).unwrap().opacity.get_untracked();
    assert!(mid > 0.05 && mid < 0.48, "expected mid-tween opacity, got {mid}");

    acanthus_anim::tick(0.200);
    scene.frame();
    assert!((scene.get(dim_node).unwrap().opacity.get_untracked() - 0.5).abs() < 0.02);

    scene.pointer_motion_at(Vec2::new(50.0, 50.0), 0.0);
    scene.pointer_button_at(MouseButton::Left, true, 0.0);
    scene.pointer_button_at(MouseButton::Left, false, 0.0);
    assert_eq!(clicks.get(), 0, "block_input=false must not emit dim_click");

    state.block_input.set(true);
    scene.frame();
    scene.pointer_button_at(MouseButton::Left, true, 0.1);
    scene.pointer_button_at(MouseButton::Left, false, 0.1);
    assert_eq!(clicks.get(), 1, "block_input=true must emit dim_click");
}

#[test]
fn ported_autohide_section_wires_i18n_toggle_conditional_slider_and_actions() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("en.json"),
        r#"{"guide":{"bar":{"autohide":{"title":"Auto-hide bar","desc":"Conceal the bar when idle"},"timeout":{"title":"Hide timeout"}}}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("de.json"),
        r#"{"guide":{"bar":{"autohide":{"title":"Leiste ausblenden","desc":"Bei Inaktivitaet verbergen"},"timeout":{"title":"Verzoegerung"}}}}"#,
    )
    .unwrap();
    let i18n = I18n::new(dir.path(), "en");

    let state = Rc::new(AutohideState { autohide: Signal::new(false), autohide_timeout: Signal::new(1000.0) });
    let actions = Actions::new("settings");
    let flushed = Rc::new(Cell::new(0u32));
    {
        let autohide = state.autohide.clone();
        actions.register(
            &["autohide"],
            None,
            move |verb, _| match verb {
                Verb::Open => autohide.set(true),
                Verb::Close => autohide.set(false),
                Verb::Toggle => autohide.set(!autohide.get_untracked()),
            },
            || {},
        );
    }
    {
        let flushed = flushed.clone();
        actions.register(&["flush"], None, move |_, _| flushed.set(flushed.get() + 1), || {});
    }

    let mut functions = Functions::standard();
    bind_actions(&mut functions, &actions);
    bind_i18n(&mut functions, &i18n);
    {
        let timeout = state.autohide_timeout.clone();
        functions.register("set_timeout", 1..=1, move |args| match args.first() {
            Some(Value::Number(v)) => {
                timeout.set(*v);
                Ok(Value::Null)
            }
            _ => Err("set_timeout expects a number".to_owned()),
        });
    }

    let doc = parse(BAR_AUTOHIDE_ACN).expect("bar_autohide.acn should parse");
    let mut scene = Scene::new(Fonts::new());
    scene.set_viewport(Vec2::new(480.0, 200.0), 1.0);
    let root = scene.root();
    let built = build(&doc, &themed_registry(), Rc::new(functions), state.clone(), &mut scene, root)
        .expect("bar_autohide.acn should compile");
    scene.frame();

    assert_eq!(built.prop("title_text", "text"), Some(Value::Text("Auto-hide bar".into())));
    assert_eq!(built.prop("timeout_row", "visible"), Some(Value::Bool(false)));

    let toggle_node = built.ids["autohide_toggle"];
    let tg = scene.geometry(toggle_node).unwrap();
    scene.pointer_motion_at(Vec2::new(tg.x + tg.w * 0.5, tg.y + tg.h * 0.5), 0.0);
    scene.pointer_button_at(MouseButton::Left, true, 0.0);
    scene.pointer_button_at(MouseButton::Left, false, 0.0);
    scene.frame();

    assert!(state.autohide.get_untracked());
    assert_eq!(built.prop("timeout_row", "visible"), Some(Value::Bool(true)));

    let slider_node = built.ids["timeout_slider"];
    let sg = scene.geometry(slider_node).unwrap();
    scene.pointer_motion_at(Vec2::new(sg.x + sg.w * 0.5, sg.y + sg.h * 0.5), 0.1);
    scene.pointer_button_at(MouseButton::Left, true, 0.1);
    scene.pointer_button_at(MouseButton::Left, false, 0.1);
    scene.frame();
    assert!(state.autohide_timeout.get_untracked() > 4000.0);
    assert_eq!(flushed.get(), 1);

    i18n.set_language("de");
    scene.frame();
    assert_eq!(built.prop("title_text", "text"), Some(Value::Text("Leiste ausblenden".into())));
}
