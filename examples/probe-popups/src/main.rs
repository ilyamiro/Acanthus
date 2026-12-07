use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use acanthus_app::Actions;
use acanthus_app::popup::{Popup, closing_on_escape};
use acanthus_core::Signal;
use acanthus_markup::{Built, Functions, Scope, Value, bind_actions, build, parse};
use acanthus_runtime::Theme;
use acanthus_scene::{Anchors, MouseArea, MouseButton, Node, Scene};
use acanthus_wayland::{Anchor, App, KeyboardInteractivity, Layer, LayerConfig};
use acanthus_widgets::standard_registry;

pub const GROUP: &str = "shell_popups";

#[derive(Clone)]
pub struct NamedPopup {
    names: &'static [&'static str],
    pub open: Signal<bool>,
}

impl NamedPopup {
    pub fn new(names: &'static [&'static str]) -> Self {
        NamedPopup { names, open: Signal::new(false) }
    }
}

impl Popup for NamedPopup {
    fn names(&self) -> &'static [&'static str] {
        self.names
    }

    fn group(&self) -> Option<&'static str> {
        Some(GROUP)
    }

    fn is_open(&self) -> bool {
        self.open.get_untracked()
    }

    fn open(&self, _: &str) {
        self.open.set(true);
    }

    fn close(&self) {
        self.open.set(false);
    }
}

#[derive(Clone)]
pub struct PopupsModel {
    pub media: NamedPopup,
    pub calendar: NamedPopup,
    pub volume: NamedPopup,
    pub network: NamedPopup,
    pub clipboard: NamedPopup,
    pub launcher: NamedPopup,
    pub track_title: Signal<String>,
    pub track_artist: Signal<String>,
    pub playing: Signal<bool>,
    pub media_progress: Signal<f32>,
    pub month_label: Signal<String>,
    pub days: Signal<Vec<String>>,
    pub volume_level: Signal<f32>,
    pub muted: Signal<bool>,
    pub wifi_enabled: Signal<bool>,
    pub networks: Signal<Vec<String>>,
    pub clips: Signal<Vec<String>>,
    pub query: Signal<String>,
    pub apps: Signal<Vec<String>>,
}

impl Default for PopupsModel {
    fn default() -> Self {
        Self::new()
    }
}

impl PopupsModel {
    pub fn new() -> Self {
        let days = (1..=28).map(|d| d.to_string()).collect();
        PopupsModel {
            media: NamedPopup::new(&["media", "player"]),
            calendar: NamedPopup::new(&["calendar", "cal"]),
            volume: NamedPopup::new(&["volume", "audio"]),
            network: NamedPopup::new(&["network", "wifi"]),
            clipboard: NamedPopup::new(&["clipboard", "clip"]),
            launcher: NamedPopup::new(&["launcher", "apps"]),
            track_title: Signal::new("Nocturne in E-flat".to_owned()),
            track_artist: Signal::new("F. Chopin".to_owned()),
            playing: Signal::new(true),
            media_progress: Signal::new(0.42),
            month_label: Signal::new("December 2026".to_owned()),
            days: Signal::new(days),
            volume_level: Signal::new(0.65),
            muted: Signal::new(false),
            wifi_enabled: Signal::new(true),
            networks: Signal::new(vec!["Studio-5G".into(), "Cafe-Guest".into(), "Lab-Mesh".into()]),
            clips: Signal::new(vec![
                "cargo nextest run".into(),
                "https://wayland.freedesktop.org".into(),
                "#89b4fa".into(),
            ]),
            query: Signal::new(String::new()),
            apps: Signal::new(vec!["Terminal".into(), "Browser".into(), "Editor".into(), "Files".into()]),
        }
    }

    pub fn register_all(&self, actions: &Actions) {
        actions.add(Rc::new(self.media.clone()));
        actions.add(Rc::new(self.calendar.clone()));
        actions.add(Rc::new(self.volume.clone()));
        actions.add(Rc::new(self.network.clone()));
        actions.add(Rc::new(self.clipboard.clone()));
        actions.add(Rc::new(self.launcher.clone()));
        let playing = self.playing.clone();
        actions.register(&["play_pause"], None, move |_, _| playing.set(!playing.get_untracked()), || {});
        let clips = self.clips.clone();
        actions.register(&["clear_clips"], None, move |_, _| clips.set(Vec::new()), || {});
    }

    pub fn any_open(&self) -> bool {
        self.media.open.get()
            || self.calendar.open.get()
            || self.volume.open.get()
            || self.network.open.get()
            || self.clipboard.open.get()
            || self.launcher.open.get()
    }

    pub fn close_all(&self) {
        self.media.close();
        self.calendar.close();
        self.volume.close();
        self.network.close();
        self.clipboard.close();
        self.launcher.close();
    }
}

impl Scope for PopupsModel {
    fn roots(&self) -> Vec<String> {
        vec!["p".to_owned()]
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        match path {
            [r, f] if r == "p" => match f.as_str() {
                "media_open" => Some(Value::Bool(self.media.open.get())),
                "calendar_open" => Some(Value::Bool(self.calendar.open.get())),
                "volume_open" => Some(Value::Bool(self.volume.open.get())),
                "network_open" => Some(Value::Bool(self.network.open.get())),
                "clipboard_open" => Some(Value::Bool(self.clipboard.open.get())),
                "launcher_open" => Some(Value::Bool(self.launcher.open.get())),
                "track_title" => Some(Value::Text(self.track_title.get())),
                "track_artist" => Some(Value::Text(self.track_artist.get())),
                "playing" => Some(Value::Bool(self.playing.get())),
                "media_progress" => Some(Value::Number(f64::from(self.media_progress.get()))),
                "month_label" => Some(Value::Text(self.month_label.get())),
                "days" => Some(Value::List(self.days.get().into_iter().map(Value::Text).collect())),
                "volume" => Some(Value::Number(f64::from(self.volume_level.get()))),
                "muted" => Some(Value::Bool(self.muted.get())),
                "wifi" => Some(Value::Bool(self.wifi_enabled.get())),
                "networks" => Some(Value::List(self.networks.get().into_iter().map(Value::Text).collect())),
                "clips" => Some(Value::List(self.clips.get().into_iter().map(Value::Text).collect())),
                "query" => Some(Value::Text(self.query.get())),
                "apps" => Some(Value::List(self.apps.get().into_iter().map(Value::Text).collect())),
                _ => None,
            },
            _ => None,
        }
    }
}

pub const POPUPS_ACN: &str = r#"acn 0
Item {
    id: layer
    width: 640
    height: 480
    PopupFrame {
        id: media_popup
        open: p.media_open
        width: 320
        height: 170
        Column {
            left: 14
            top: 14
            spacing: 8
            Text { text: p.track_title; font_size: 15; font_weight: 600 }
            Text { text: p.track_artist; font_size: 12; color: #a6adc8 }
            WaveSeek { width: 292; height: 24; value: p.media_progress; playing: p.playing }
            IconButton { width: 32; height: 32; glyph: "P"; on_click: action("play_pause") }
        }
    }
    PopupFrame {
        id: calendar_popup
        open: p.calendar_open
        width: 300
        height: 220
        Column {
            left: 12
            top: 12
            spacing: 6
            Text { text: p.month_label; font_size: 15; font_weight: 600 }
            Row {
                spacing: 4
                Repeater {
                    count: 7
                    Rect {
                        width: 34
                        height: 24
                        radius: 4
                        color: #313244
                        Text { center: true; text: p.days[index]; font_size: 11 }
                    }
                }
            }
        }
    }
    PopupFrame {
        id: volume_popup
        open: p.volume_open
        width: 300
        height: 120
        Column {
            left: 14
            top: 14
            spacing: 10
            Text { text: "Audio volume"; font_size: 14; font_weight: 600 }
            Slider { width: 268; value: p.volume }
            Toggle { checked: p.muted }
        }
    }
    PopupFrame {
        id: network_popup
        open: p.network_open
        width: 300
        height: 200
        Column {
            left: 14
            top: 14
            spacing: 8
            Row {
                spacing: 12
                Text { text: "Wi-Fi"; font_size: 14; font_weight: 600 }
                Toggle { checked: p.wifi }
            }
            Repeater {
                count: 3
                Rect {
                    width: 270
                    height: 30
                    radius: 6
                    color: #313244
                    Text { left: 10; v_center: true; text: p.networks[index]; font_size: 12 }
                }
            }
        }
    }
    PopupFrame {
        id: clipboard_popup
        open: p.clipboard_open
        width: 320
        height: 210
        Column {
            left: 14
            top: 14
            spacing: 8
            Row {
                spacing: 12
                Text { text: "Clipboard"; font_size: 14; font_weight: 600 }
                IconButton { width: 28; height: 28; glyph: "X"; on_click: action("clear_clips") }
            }
            Repeater {
                count: 3
                Rect {
                    width: 290
                    height: 30
                    radius: 6
                    color: #313244
                    Text { left: 10; v_center: true; text: p.clips[index]; font_size: 12 }
                }
            }
        }
    }
    PopupFrame {
        id: launcher_popup
        open: p.launcher_open
        width: 340
        height: 240
        Column {
            left: 14
            top: 14
            spacing: 8
            SearchField { width: 310; height: 34; text: p.query; placeholder: "Search apps..." }
            Repeater {
                count: 4
                Rect {
                    width: 310
                    height: 30
                    radius: 6
                    color: #313244
                    Text { left: 10; v_center: true; text: p.apps[index]; font_size: 12 }
                }
            }
        }
    }
}
"#;

pub fn build_popups(scene: &mut Scene, model: PopupsModel, actions: Rc<Actions>) -> (Built, acanthus_scene::NodeId) {
    let root = scene.root();
    let dismiss_model = model.clone();
    let esc_model = model.clone();
    let backdrop = scene.add(
        root,
        Node::item()
            .anchors(Anchors::fill(0.0))
            .focusable(true)
            .mouse(MouseArea::new().on_click(move |button| {
                if button == MouseButton::Left {
                    dismiss_model.close_all();
                }
            }))
            .on_key(closing_on_escape(move || esc_model.close_all(), |_| false)),
    );
    let container = scene.add(root, Node::item().x(160.0).y(48.0).width(340.0).height(260.0).mouse(MouseArea::new()));

    let theme = Theme::new();
    let tokens = theme.tokens;
    let registry =
        standard_registry().with_colors(move |name| theme.role(name)).with_scales(move |scale| tokens.scale(scale));
    let mut functions = Functions::standard();
    bind_actions(&mut functions, &actions);
    let doc = parse(POPUPS_ACN).expect("valid popup markup");
    let built = build(&doc, &registry, Rc::new(functions), Rc::new(model), scene, container).expect("build popups");
    (built, backdrop)
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut app = App::new()?;
    let model = PopupsModel::new();
    let actions = Actions::new(GROUP);
    model.register_all(&actions);
    let any_open = Signal::new(false);
    let m_watch = model.clone();
    let any_sig = any_open.clone();
    let _watch = acanthus_core::Effect::new(move || any_sig.set(m_watch.any_open()));

    let mut keeps = Vec::new();
    app.per_output_lazy(
        any_open,
        Duration::from_millis(320),
        |_| {
            LayerConfig::new("probe-popups")
                .layer(Layer::Overlay)
                .anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT)
                .keyboard(KeyboardInteractivity::OnDemand)
                .exclusive_zone(-1)
        },
        move |scene, _| {
            keeps.push(build_popups(scene, model.clone(), actions.clone()));
        },
    );
    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use acanthus_app::testing::{Headless, Script};
    use acanthus_core::Vec2;
    use acanthus_scene::{Fonts, Key, KeyEvent};

    use super::*;

    #[test]
    fn exclusive_group_switches_between_all_six_popups() {
        let model = PopupsModel::new();
        let actions = Actions::new(GROUP);
        model.register_all(&actions);

        for name in ["media", "calendar", "volume", "network", "clipboard", "launcher"] {
            actions.dispatch("open", name, "");
            assert!(model.any_open());
            let open_count = [
                model.media.is_open(),
                model.calendar.is_open(),
                model.volume.is_open(),
                model.network.is_open(),
                model.clipboard.is_open(),
                model.launcher.is_open(),
            ]
            .into_iter()
            .filter(|b| *b)
            .count();
            assert_eq!(open_count, 1, "exclusive group failed on {name}");
        }
        actions.dispatch("toggle", "launcher", "");
        assert!(!model.any_open());
    }

    #[test]
    fn escape_and_click_outside_dismiss_while_inside_click_keeps_open() {
        let model = PopupsModel::new();
        let actions = Actions::new(GROUP);
        model.register_all(&actions);
        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(640.0, 480.0), 1.0);
        let (_built, backdrop) = build_popups(&mut scene, model.clone(), actions.clone());

        actions.dispatch("open", "media", "");
        acanthus_anim::tick(0.4);
        scene.frame();
        assert!(model.media.is_open());

        scene.pointer_motion_at(Vec2::new(220.0, 100.0), 0.1);
        scene.pointer_button_at(MouseButton::Left, true, 0.1);
        scene.pointer_button_at(MouseButton::Left, false, 0.1);
        assert!(model.media.is_open(), "clicking inside the popup card must not dismiss");

        scene.pointer_motion_at(Vec2::new(10.0, 10.0), 0.2);
        scene.pointer_button_at(MouseButton::Left, true, 0.2);
        scene.pointer_button_at(MouseButton::Left, false, 0.2);
        assert!(!model.media.is_open(), "clicking outside must dismiss");

        actions.dispatch("open", "calendar", "");
        assert!(model.calendar.is_open());
        scene.set_focus(Some(backdrop));
        assert!(scene.key_event(&KeyEvent::new(Key::Escape)));
        assert!(!model.calendar.is_open(), "Escape must dismiss");
    }

    #[test]
    fn popup_frame_morph_animates_across_headless_frames() {
        let Ok(headless) = Headless::new(640, 480, 1.0) else { return };
        let model = PopupsModel::new();
        let actions = Actions::new(GROUP);
        model.register_all(&actions);
        let mut scene = Scene::new(Fonts::new());
        let (_built, _backdrop) = build_popups(&mut scene, model.clone(), actions.clone());

        actions.dispatch("open", "volume", "");
        let run = headless.run(&mut scene, &Script::new(), 300);
        assert!(run.drawn_frames() >= 3, "expected morph animation frames, got {}", run.drawn_frames());
        assert!(run.image.painted() > 1000);
    }
}
