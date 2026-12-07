use std::error::Error;
use std::rc::Rc;

use acanthus_app::Actions;
use acanthus_core::{Effect, Rect, Signal};
use acanthus_markup::{Built, Functions, Scope, Value, bind_actions, build, parse};
use acanthus_runtime::{Clock, Theme};
use acanthus_scene::{LayerGeometry, Scene};
use acanthus_services::platform::dbus::BusKind;
use acanthus_services::platform::upower::UPower;
use acanthus_wayland::{Anchor, App, Layer, LayerConfig};
use acanthus_widgets::standard_registry;

pub const BAR_THICKNESS: u32 = 36;
pub const AUTOHIDE_STRIP: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarEdge {
    Top,
    Bottom,
    Left,
    Right,
}

impl BarEdge {
    pub fn layer_config(self, autohide: bool) -> LayerConfig {
        let (anchor, w, h) = match self {
            BarEdge::Top => (Anchor::TOP | Anchor::LEFT | Anchor::RIGHT, 0, BAR_THICKNESS),
            BarEdge::Bottom => (Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT, 0, BAR_THICKNESS),
            BarEdge::Left => (Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT, BAR_THICKNESS, 0),
            BarEdge::Right => (Anchor::TOP | Anchor::BOTTOM | Anchor::RIGHT, BAR_THICKNESS, 0),
        };
        let exclusive = if autohide { 0 } else { BAR_THICKNESS as i32 };
        LayerConfig::new("probe-bar").layer(Layer::Top).anchor(anchor).size(w, h).exclusive_zone(exclusive)
    }

    pub fn layer_geometry(self, autohide: bool) -> LayerGeometry {
        let (w, h) = match self {
            BarEdge::Top | BarEdge::Bottom => (0, BAR_THICKNESS),
            BarEdge::Left | BarEdge::Right => (BAR_THICKNESS, 0),
        };
        LayerGeometry {
            top: matches!(self, BarEdge::Top | BarEdge::Left | BarEdge::Right),
            bottom: matches!(self, BarEdge::Bottom | BarEdge::Left | BarEdge::Right),
            left: matches!(self, BarEdge::Top | BarEdge::Bottom | BarEdge::Left),
            right: matches!(self, BarEdge::Top | BarEdge::Bottom | BarEdge::Right),
            size: (w, h),
            margin: [0; 4],
            exclusive_zone: if autohide { 0 } else { BAR_THICKNESS as i32 },
        }
    }

    pub fn input_rect(self, viewport_w: f32, viewport_h: f32, revealed: bool) -> Rect {
        let strip = if revealed { BAR_THICKNESS as f32 } else { AUTOHIDE_STRIP };
        match self {
            BarEdge::Top => Rect::new(0.0, 0.0, viewport_w, strip),
            BarEdge::Bottom => Rect::new(0.0, (viewport_h - strip).max(0.0), viewport_w, strip),
            BarEdge::Left => Rect::new(0.0, 0.0, strip, viewport_h),
            BarEdge::Right => Rect::new((viewport_w - strip).max(0.0), 0.0, strip, viewport_h),
        }
    }
}

#[derive(Clone)]
pub struct BarModel {
    pub edge: BarEdge,
    pub autohide: Signal<bool>,
    pub revealed: Signal<bool>,
    pub workspace: Signal<String>,
    pub time: Signal<String>,
    pub battery: Signal<String>,
    pub volume: Signal<String>,
    pub network: Signal<String>,
    pub output_name: Signal<String>,
}

impl BarModel {
    pub fn new(edge: BarEdge) -> Self {
        BarModel {
            edge,
            autohide: Signal::new(false),
            revealed: Signal::new(true),
            workspace: Signal::new("WS 1".to_owned()),
            time: Signal::new("12:00".to_owned()),
            battery: Signal::new("100%".to_owned()),
            volume: Signal::new("Vol 65%".to_owned()),
            network: Signal::new("Wi-Fi".to_owned()),
            output_name: Signal::new("eDP-1".to_owned()),
        }
    }

    pub fn visible(&self) -> bool {
        !self.autohide.get() || self.revealed.get()
    }
}

impl Scope for BarModel {
    fn roots(&self) -> Vec<String> {
        vec!["bar".to_owned()]
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        match path {
            [root, field] if root == "bar" => match field.as_str() {
                "visible" => Some(Value::Bool(self.visible())),
                "workspace" => Some(Value::Text(self.workspace.get())),
                "time" => Some(Value::Text(self.time.get())),
                "battery" => Some(Value::Text(self.battery.get())),
                "volume" => Some(Value::Text(self.volume.get())),
                "network" => Some(Value::Text(self.network.get())),
                "output" => Some(Value::Text(self.output_name.get())),
                _ => None,
            },
            _ => None,
        }
    }
}

pub const BAR_TOP_ACN: &str = r#"acn 0
Rect {
    id: surface
    width: 1280
    height: 36
    color: #1e1e2e
    visible: bar.visible
    Row {
        id: faces
        left: 10
        top: 4
        spacing: 8
        Rect {
            id: ws_face
            width: 80
            height: 28
            radius: 6
            color: #313244
            on_click: action("cycle_workspace")
            Text { center: true; text: bar.workspace; font_size: 12; color: #cdd6f4 }
        }
        Rect {
            id: out_face
            width: 80
            height: 28
            radius: 6
            color: #313244
            Text { center: true; text: bar.output; font_size: 12; color: #a6adc8 }
        }
        Rect {
            id: net_face
            width: 84
            height: 28
            radius: 6
            color: #313244
            Text { center: true; text: bar.network; font_size: 12; color: #a6e3a1 }
        }
        Rect {
            id: vol_face
            width: 92
            height: 28
            radius: 6
            color: #313244
            on_click: action("toggle_mute")
            Text { center: true; text: bar.volume; font_size: 12; color: #89b4fa }
        }
        Rect {
            id: bat_face
            width: 84
            height: 28
            radius: 6
            color: #313244
            Text { center: true; text: bar.battery; font_size: 12; color: #f9e2af }
        }
        Rect {
            id: clock_face
            width: 96
            height: 28
            radius: 6
            color: #45475a
            Text { center: true; text: bar.time; font_size: 13; color: #cdd6f4 }
        }
    }
}
"#;

pub const BAR_SIDE_ACN: &str = r#"acn 0
Rect {
    id: surface
    width: 36
    height: 720
    color: #1e1e2e
    visible: bar.visible
    Column {
        id: faces
        left: 2
        top: 8
        spacing: 8
        Rect {
            id: ws_face
            width: 32
            height: 32
            radius: 6
            color: #313244
            on_click: action("cycle_workspace")
            Text { center: true; text: bar.workspace; font_size: 10; color: #cdd6f4 }
        }
        Rect {
            id: vol_face
            width: 32
            height: 32
            radius: 6
            color: #313244
            on_click: action("toggle_mute")
            Text { center: true; text: bar.volume; font_size: 10; color: #89b4fa }
        }
        Rect {
            id: bat_face
            width: 32
            height: 32
            radius: 6
            color: #313244
            Text { center: true; text: bar.battery; font_size: 10; color: #f9e2af }
        }
        Rect {
            id: clock_face
            width: 32
            height: 36
            radius: 6
            color: #45475a
            Text { center: true; text: bar.time; font_size: 10; color: #cdd6f4 }
        }
    }
}
"#;

pub fn build_bar(scene: &mut Scene, model: BarModel, actions: Rc<Actions>) -> (Built, Effect) {
    let theme = Theme::new();
    let tokens = theme.tokens;
    let registry =
        standard_registry().with_colors(move |name| theme.role(name)).with_scales(move |scale| tokens.scale(scale));
    let mut functions = Functions::standard();
    bind_actions(&mut functions, &actions);
    let src = match model.edge {
        BarEdge::Top | BarEdge::Bottom => BAR_TOP_ACN,
        BarEdge::Left | BarEdge::Right => BAR_SIDE_ACN,
    };
    let doc = parse(src).expect("valid bar markup");
    let root = scene.root();
    let built = build(&doc, &registry, Rc::new(functions), Rc::new(model.clone()), scene, root).expect("build bar");

    let input_region = scene.input_region();
    let layer_geometry = scene.layer_geometry();
    let viewport = scene.viewport();
    let edge = model.edge;
    let autohide = model.autohide.clone();
    let revealed = model.revealed.clone();
    let region_effect = Effect::new(move || {
        let vp = viewport.get();
        let auto = autohide.get();
        let shown = !auto || revealed.get();
        input_region.set(Some(vec![edge.input_rect(vp.x, vp.y, shown)]));
        layer_geometry.set(Some(edge.layer_geometry(auto)));
    });
    (built, region_effect)
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let edge = match std::env::args().nth(1).as_deref() {
        Some("left") => BarEdge::Left,
        Some("right") => BarEdge::Right,
        Some("bottom") => BarEdge::Bottom,
        _ => BarEdge::Top,
    };
    let mut app = App::new()?;
    let handle = app.loop_handle();
    let clock = Clock::simple("HH:mm");
    clock.attach(&handle)?;
    let upower = UPower::start(&handle, BusKind::System)?;

    let model = BarModel::new(edge);
    let time_sig = clock.time();
    let bat_dev = upower.display_device.clone();
    let m_time = model.time.clone();
    let m_bat = model.battery.clone();
    let sync = Effect::new(move || {
        m_time.set(time_sig.get());
        if bat_dev.ready.get() {
            m_bat.set(format!("{}%", bat_dev.percentage.get().round() as i32));
        }
    });

    let actions = Actions::new("bar");
    let ws_num = std::rc::Rc::new(std::cell::Cell::new(1u32));
    let ws_sig = model.workspace.clone();
    actions.register(
        &["cycle_workspace"],
        None,
        move |_, _| {
            let next = (ws_num.get() % 5) + 1;
            ws_num.set(next);
            ws_sig.set(format!("WS {next}"));
        },
        || {},
    );
    let muted = std::rc::Rc::new(std::cell::Cell::new(false));
    let vol_sig = model.volume.clone();
    actions.register(
        &["toggle_mute"],
        None,
        move |_, _| {
            let now = !muted.get();
            muted.set(now);
            vol_sig.set(if now { "Muted".to_owned() } else { "Vol 65%".to_owned() });
        },
        || {},
    );

    let mut keeps = Vec::new();
    app.per_output(
        move |_| edge.layer_config(false),
        move |scene, info| {
            let per_out = model.clone();
            per_out.output_name.set(info.name.clone());
            keeps.push(build_bar(scene, per_out, actions.clone()));
        },
    );

    app.run()?;
    drop((sync, upower, clock));
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use acanthus_app::testing::{Headless, Script};
    use acanthus_core::Vec2;
    use acanthus_scene::Fonts;

    use super::*;

    fn test_actions(model: &BarModel) -> (Rc<Actions>, Rc<Cell<u32>>) {
        let actions = Actions::new("bar");
        let clicks = Rc::new(Cell::new(0u32));
        let c = clicks.clone();
        let ws = model.workspace.clone();
        actions.register(
            &["cycle_workspace"],
            None,
            move |_, _| {
                c.set(c.get() + 1);
                ws.set(format!("WS {}", c.get() + 1));
            },
            || {},
        );
        let vol = model.volume.clone();
        actions.register(
            &["toggle_mute"],
            None,
            move |_, _| {
                vol.set("Muted".to_owned());
            },
            || {},
        );
        (actions, clicks)
    }

    #[test]
    fn top_and_side_edges_compute_exclusive_zone_and_autohide_input_regions() {
        let top = BarEdge::Top.layer_config(false);
        assert_eq!(top.exclusive_zone, BAR_THICKNESS as i32);
        assert_eq!(top.anchor, Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);

        let top_auto = BarEdge::Top.layer_config(true);
        assert_eq!(top_auto.exclusive_zone, 0);

        let side = BarEdge::Left.layer_config(false);
        assert_eq!(side.anchor, Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT);
        assert_eq!((side.width, side.height), (BAR_THICKNESS, 0));

        assert_eq!(BarEdge::Top.input_rect(1280.0, 36.0, false).h, AUTOHIDE_STRIP);
        assert_eq!(BarEdge::Top.input_rect(1280.0, 36.0, true).h, BAR_THICKNESS as f32);
        assert_eq!(BarEdge::Left.input_rect(36.0, 720.0, false).w, AUTOHIDE_STRIP);
        assert_eq!(BarEdge::Right.input_rect(36.0, 720.0, false).x, 36.0 - AUTOHIDE_STRIP);
    }

    #[test]
    fn bar_markup_updates_faces_and_input_region_on_autohide() {
        let model = BarModel::new(BarEdge::Top);
        let (actions, _) = test_actions(&model);
        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(1280.0, 36.0), 1.0);
        let (_built, _fx) = build_bar(&mut scene, model.clone(), actions);
        let first = scene.frame();
        assert!(!first.primitives.is_empty());
        assert_eq!(scene.input_region().get_untracked().unwrap()[0].h, BAR_THICKNESS as f32);
        assert_eq!(scene.layer_geometry().get_untracked().unwrap().exclusive_zone, BAR_THICKNESS as i32);

        model.autohide.set(true);
        model.revealed.set(false);
        assert_eq!(scene.input_region().get_untracked().unwrap()[0].h, AUTOHIDE_STRIP);
        assert_eq!(scene.layer_geometry().get_untracked().unwrap().exclusive_zone, 0);

        model.revealed.set(true);
        model.time.set("12:01".to_owned());
        model.battery.set("88%".to_owned());
        assert!(scene.frame().changed);
        assert_eq!(scene.input_region().get_untracked().unwrap()[0].h, BAR_THICKNESS as f32);
    }

    #[test]
    fn side_bar_and_headless_click_trigger_actions() {
        let side_model = BarModel::new(BarEdge::Left);
        let (side_actions, _) = test_actions(&side_model);
        let mut side_scene = Scene::new(Fonts::new());
        side_scene.set_viewport(Vec2::new(36.0, 720.0), 1.0);
        let (_built, _fx) = build_bar(&mut side_scene, side_model, side_actions);
        assert!(!side_scene.frame().primitives.is_empty());

        let top_model = BarModel::new(BarEdge::Top);
        let (top_actions, clicks) = test_actions(&top_model);
        let mut scene = Scene::new(Fonts::new());
        let (_built, _fx) = build_bar(&mut scene, top_model.clone(), top_actions);
        let Ok(headless) = Headless::new(640, 36, 1.0) else { return };
        let script = Script::parse("40,18@50 click@100").unwrap();
        let run = headless.run(&mut scene, &script, 150);
        assert!(run.image.painted() > 1000);
        assert_eq!(clicks.get(), 1);
        assert_eq!(top_model.workspace.get_untracked(), "WS 2");
    }
}
