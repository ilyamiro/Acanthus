use std::cell::RefCell;
use std::rc::Rc;

use acanthus_app::{Actions, Verb};
use acanthus_core::{Color, Signal, Vec2};
use acanthus_markup::{Functions, Scope, Value, bind_actions, build, parse};
use acanthus_runtime::Theme;
use acanthus_scene::{Fonts, Kind, MouseButton, Scene};
use acanthus_widgets::standard_registry;

struct CalendarState {
    open: Signal<bool>,
    month: Signal<String>,
    weekdays: Vec<String>,
    days: Signal<Vec<String>>,
    today: Signal<usize>,
    selected: Signal<usize>,
}

impl Scope for CalendarState {
    fn roots(&self) -> Vec<String> {
        vec!["cal".to_owned()]
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        match path {
            [r, f] if r == "cal" => match f.as_str() {
                "open" => Some(Value::Bool(self.open.get())),
                "month" => Some(Value::Text(self.month.get())),
                "weekdays" => Some(Value::List(self.weekdays.iter().cloned().map(Value::Text).collect())),
                "days" => Some(Value::List(self.days.get().into_iter().map(Value::Text).collect())),
                "today" => Some(Value::Number(self.today.get() as f64)),
                "selected" => Some(Value::Number(self.selected.get() as f64)),
                _ => None,
            },
            _ => None,
        }
    }
}

const CALENDAR_ACN: &str = r#"acn 0
PopupFrame {
    id: frame
    open: cal.open
    width: 308
    height: 292
    Column {
        id: layout
        left: 12
        top: 12
        spacing: 8
        Row {
            id: header
            spacing: 8
            IconButton {
                id: prev_btn
                width: 28
                height: 28
                glyph: "<"
                on_click: action("prev_month")
            }
            Text {
                id: month_label
                width: 212
                height: 28
                text: cal.month
                font_size: 15
            }
            IconButton {
                id: next_btn
                width: 28
                height: 28
                glyph: ">"
                on_click: action("next_month")
            }
        }
        Row {
            id: weekday_row
            spacing: 4
            Repeater {
                count: 7
                Text {
                    width: 36
                    height: 20
                    text: cal.weekdays[index]
                    font_size: 11
                }
            }
        }
        Column {
            id: grid
            spacing: 4
            Repeater {
                count: 6
                Row {
                    spacing: 4
                    Repeater {
                        count: 7
                        Rect {
                            width: 36
                            height: 28
                            radius: 6
                            color: (index == cal.selected) ? #89b4fa : ((index == cal.today) ? #45475a : #1e1e2e)
                            on_click: action("pick_day")
                            Text {
                                center: true
                                text: cal.days[index]
                                font_size: 12
                            }
                        }
                    }
                }
            }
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
fn calendar_popup_module_in_markup_opens_navigates_and_renders_grid() {
    let state = Rc::new(CalendarState {
        open: Signal::new(false),
        month: Signal::new("November 2026".to_owned()),
        weekdays: ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].into_iter().map(str::to_owned).collect(),
        days: Signal::new((1..=42).map(|d| ((d - 1) % 30 + 1).to_string()).collect()),
        today: Signal::new(1),
        selected: Signal::new(1),
    });
    let actions = Actions::new("popup");
    {
        let open = state.open.clone();
        let close = state.open.clone();
        actions.register(
            &["calendar"],
            Some("popup"),
            move |verb, _| match verb {
                Verb::Open => open.set(true),
                Verb::Close => open.set(false),
                Verb::Toggle => open.set(!open.get_untracked()),
            },
            move || close.set(false),
        );
    }
    let clicks = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    {
        let (month, clicks) = (state.month.clone(), clicks.clone());
        actions.register(
            &["next_month"],
            None,
            move |_, _| {
                month.set("December 2026".to_owned());
                clicks.borrow_mut().push("next");
            },
            || {},
        );
    }
    {
        let (month, clicks) = (state.month.clone(), clicks.clone());
        actions.register(
            &["prev_month"],
            None,
            move |_, _| {
                month.set("October 2026".to_owned());
                clicks.borrow_mut().push("prev");
            },
            || {},
        );
    }
    {
        let (selected, clicks) = (state.selected.clone(), clicks.clone());
        actions.register(
            &["pick_day"],
            None,
            move |_, _| {
                selected.set(4);
                clicks.borrow_mut().push("pick");
            },
            || {},
        );
    }

    let mut functions = Functions::standard();
    bind_actions(&mut functions, &actions);
    let doc = parse(CALENDAR_ACN).unwrap();
    let registry = themed_registry();
    let mut scene = Scene::new(Fonts::new());
    let root = scene.root();
    let built = build(&doc, &registry, Rc::new(functions), state.clone(), &mut scene, root).unwrap();
    scene.set_viewport(Vec2::new(400.0, 400.0), 1.0);
    scene.frame();

    let frame = built.ids["frame"];
    assert!(!scene.get(frame).unwrap().visible.get_untracked());

    assert!(actions.dispatch("open", "calendar", ""));
    acanthus_anim::tick(0.3);
    scene.frame();
    assert!(scene.get(frame).unwrap().visible.get_untracked());
    assert_eq!(scene.geometry(frame).unwrap().w, 308.0);

    let grid = built.ids["grid"];
    let weeks = scene.get(grid).unwrap().children().to_vec();
    assert_eq!(weeks.len(), 6);
    let total_cells: usize = weeks.iter().map(|w| scene.get(*w).unwrap().children().len()).sum();
    assert_eq!(total_cells, 42);

    let next_btn = built.ids["next_btn"];
    let rect = scene.geometry(next_btn).unwrap();
    scene.pointer_motion_at(Vec2::new(rect.x + 10.0, rect.y + 10.0), 0.0);
    scene.pointer_button_at(MouseButton::Left, true, 0.0);
    scene.pointer_button_at(MouseButton::Left, false, 0.0);
    assert_eq!(state.month.get_untracked(), "December 2026");

    let label_node = built.ids["month_label"];
    let Kind::Text(style) = &scene.get(label_node).unwrap().kind else { panic!("expected text") };
    assert_eq!(style.text.get_untracked(), "December 2026");

    assert!(actions.dispatch("close", "", ""));
    acanthus_anim::tick(0.3);
    scene.frame();
    assert!(!scene.get(frame).unwrap().visible.get_untracked());
}

struct HelloScope {
    fields: Vec<(&'static str, Signal<Value>)>,
}

impl Scope for HelloScope {
    fn roots(&self) -> Vec<String> {
        self.fields.iter().map(|(k, _)| (*k).to_owned()).collect()
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        match path {
            [name] => self.fields.iter().find(|(k, _)| k == name).map(|(_, s)| s.get()),
            _ => None,
        }
    }
}

fn text_of(scene: &Scene, id: acanthus_scene::NodeId) -> String {
    let Kind::Text(style) = &scene.get(id).unwrap().kind else { panic!("expected text") };
    style.text.get_untracked()
}

#[test]
fn hello_examples_build_in_markup_matching_rust_views() {
    let registry = themed_registry();

    let bar_src = r#"acn 0
Rect {
    id: background
    fill: true
    color: #1e1e2e
    Text { id: clock; center: true; text: time; color: #cdd6f4; font_size: 15 }
    Text { id: bat; right: 12; v_center: true; text: battery; color: #a6e3a1; font_size: 13 }
    Text { id: tag; left: 12; v_center: true; text: "hello-bar"; color: #89b4fa; font_size: 13 }
}"#;
    let time = Signal::new(Value::Text("12:34".into()));
    let battery = Signal::new(Value::Text("88%".into()));
    let scope = Rc::new(HelloScope { fields: vec![("time", time.clone()), ("battery", battery.clone())] });
    let mut scene = Scene::new(Fonts::new());
    let root = scene.root();
    let built =
        build(&parse(bar_src).unwrap(), &registry, Rc::new(Functions::standard()), scope, &mut scene, root).unwrap();
    scene.set_viewport(Vec2::new(1280.0, 32.0), 1.0);
    scene.frame();
    assert_eq!(scene.geometry(built.ids["background"]).unwrap().w, 1280.0);
    assert_eq!(text_of(&scene, built.ids["clock"]), "12:34");
    assert_eq!(text_of(&scene, built.ids["bat"]), "88%");
    time.set(Value::Text("12:35".into()));
    assert_eq!(text_of(&scene, built.ids["clock"]), "12:35");

    let popup_src = r#"acn 0
Rect {
    id: card
    center: true
    width: 320
    height: 140
    radius: 16
    color: #1e1e2e
    visible: open
    Text { id: greeting; center: true; text: message; color: #cdd6f4; font_size: 22 }
}"#;
    let open = Signal::new(Value::Bool(false));
    let message = Signal::new(Value::Text("Hello!".into()));
    let scope = Rc::new(HelloScope { fields: vec![("open", open.clone()), ("message", message.clone())] });
    let mut scene = Scene::new(Fonts::new());
    let root = scene.root();
    let built =
        build(&parse(popup_src).unwrap(), &registry, Rc::new(Functions::standard()), scope, &mut scene, root).unwrap();
    scene.set_viewport(Vec2::new(800.0, 600.0), 1.0);
    scene.frame();
    assert!(!scene.get(built.ids["card"]).unwrap().visible.get_untracked());
    open.set(Value::Bool(true));
    message.set(Value::Text("Hello, Ada!".into()));
    scene.frame();
    let card_geo = scene.geometry(built.ids["card"]).unwrap();
    assert_eq!((card_geo.w, card_geo.h), (320.0, 140.0));
    assert_eq!(text_of(&scene, built.ids["greeting"]), "Hello, Ada!");

    let widget_src = r#"acn 0
Rect {
    id: card
    fill: true
    radius: 20
    color: #1e1e2eb3
    Text { id: clock; left: 20; top: 14; text: time; color: #cdd6f4; font_size: 36 }
    Text { id: title_label; left: 20; bottom: 36; text: title; color: #89b4fa; font_size: 14 }
    Text { id: artist_label; left: 20; bottom: 16; text: artist; color: #a6adc8; font_size: 12 }
}"#;
    let title = Signal::new(Value::Text("Nocturne".into()));
    let artist = Signal::new(Value::Text("Chopin".into()));
    let scope = Rc::new(HelloScope {
        fields: vec![("time", time.clone()), ("title", title.clone()), ("artist", artist.clone())],
    });
    let mut scene = Scene::new(Fonts::new());
    let root = scene.root();
    let built =
        build(&parse(widget_src).unwrap(), &registry, Rc::new(Functions::standard()), scope, &mut scene, root).unwrap();
    scene.set_viewport(Vec2::new(280.0, 140.0), 1.0);
    scene.frame();
    assert_eq!(text_of(&scene, built.ids["title_label"]), "Nocturne");
    assert_eq!(text_of(&scene, built.ids["artist_label"]), "Chopin");
    let Kind::Rect(style) = &scene.get(built.ids["card"]).unwrap().kind else { panic!("expected rect") };
    assert_eq!(style.color.get_untracked(), Color::hexa(0x1e1e_2eb3));
}
