use std::error::Error;
use std::rc::Rc;

use acanthus_app::Actions;
use acanthus_core::Signal;
use acanthus_markup::{Built, Functions, Scope, Value, bind_actions, build, parse};
use acanthus_runtime::Theme;
use acanthus_scene::Scene;
use acanthus_services::platform::file_chooser::{Filter, PickMode, PickSpec};
use acanthus_wayland::{App, WindowConfig};
use acanthus_widgets::standard_registry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    Toggle,
    Slider,
    Number,
    Time,
    Checkbox,
    FilePick,
}

#[derive(Debug, Clone)]
pub struct ControlSchema {
    pub label: &'static str,
    pub kind: ControlKind,
}

#[derive(Debug, Clone)]
pub struct PageSchema {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub controls: Vec<ControlSchema>,
}

pub fn settings_catalog() -> Vec<PageSchema> {
    let entries: &[(&str, &str, &str, ControlKind, &str)] = &[
        ("appearance-theme", "Theme & colours", "Appearance", ControlKind::Toggle, "Follow wallpaper palette"),
        ("appearance-fonts", "Typography", "Appearance", ControlKind::Number, "Base font size"),
        ("appearance-motion", "Animations", "Appearance", ControlKind::Toggle, "Reduced motion"),
        ("appearance-blur", "Surface blur", "Appearance", ControlKind::Slider, "Blur radius"),
        ("appearance-radii", "Corner radii", "Appearance", ControlKind::Number, "Card corner radius"),
        ("appearance-wallpaper", "Wallpaper", "Appearance", ControlKind::FilePick, "Choose wallpaper file"),
        ("bar-layout", "Bar position", "Bar", ControlKind::Toggle, "Autohide bar"),
        ("bar-clock", "Clock format", "Bar", ControlKind::Time, "Quiet hours start"),
        ("bar-workspaces", "Workspaces", "Bar", ControlKind::Number, "Visible workspace pills"),
        ("bar-tray", "System tray", "Bar", ControlKind::Checkbox, "Show passive tray icons"),
        ("dock-behavior", "Dock behavior", "Dock", ControlKind::Toggle, "Hover magnification"),
        ("dock-size", "Dock icon size", "Dock", ControlKind::Number, "Icon pixel size"),
        ("popups-morph", "Popup transitions", "Popups", ControlKind::Slider, "Morph duration"),
        ("popups-calendar", "Calendar popup", "Popups", ControlKind::Checkbox, "Show week numbers"),
        ("audio-output", "Audio output", "System", ControlKind::Slider, "Master volume"),
        ("audio-mic", "Microphone", "System", ControlKind::Toggle, "Noise suppression"),
        ("network-wifi", "Wi-Fi", "System", ControlKind::Toggle, "Auto-connect saved networks"),
        ("network-vpn", "VPN profiles", "System", ControlKind::FilePick, "Import WireGuard config"),
        ("power-battery", "Battery & power", "System", ControlKind::Number, "Low battery threshold"),
        ("power-night", "Night light", "System", ControlKind::Time, "Night light schedule"),
        ("notify-dnd", "Do not disturb", "Notifications", ControlKind::Toggle, "Mute during fullscreen"),
        ("notify-timeout", "Notification timeout", "Notifications", ControlKind::Number, "Default timeout seconds"),
        ("lock-security", "Screen lock", "Security", ControlKind::Checkbox, "Enable fingerprint unlock"),
        ("plugins-manage", "Native plugins", "Advanced", ControlKind::Toggle, "Safe mode on startup"),
    ];
    entries
        .iter()
        .map(|(id, title, category, kind, label)| PageSchema {
            id,
            title,
            category,
            controls: vec![ControlSchema { label, kind: *kind }],
        })
        .collect()
}

pub fn filter_pages<'a>(pages: &'a [PageSchema], query: &str) -> Vec<&'a PageSchema> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return pages.iter().collect();
    }
    pages
        .iter()
        .filter(|p| {
            p.title.to_lowercase().contains(&needle)
                || p.category.to_lowercase().contains(&needle)
                || p.controls.iter().any(|c| c.label.to_lowercase().contains(&needle))
        })
        .collect()
}

pub fn generate_page_acn(page: &PageSchema) -> String {
    let mut out = String::from("acn 0\nColumn {\n    spacing: 10\n");
    out.push_str(&format!("    Text {{ text: \"{}\"; font_size: 16; font_weight: 600 }}\n", page.title));
    out.push_str(&format!("    Text {{ text: \"{}\"; font_size: 12; color: #a6adc8 }}\n", page.category));
    for control in &page.controls {
        out.push_str("    Row {\n        spacing: 12\n");
        out.push_str(&format!("        Text {{ text: \"{}\"; font_size: 13 }}\n", control.label));
        match control.kind {
            ControlKind::Toggle => out.push_str("        Toggle { checked: s.flag }\n"),
            ControlKind::Slider => out.push_str("        Slider { width: 200; value: s.slider }\n"),
            ControlKind::Number => out.push_str("        NumberSelector { value: s.number; min: 0; max: 100 }\n"),
            ControlKind::Time => out.push_str("        TimeSelector { minutes: s.minutes; minute_step: 5 }\n"),
            ControlKind::Checkbox => out.push_str("        Checkbox { checked: s.flag; label: \"Enabled\" }\n"),
            ControlKind::FilePick => out.push_str(
                "        IconButton { width: 32; height: 32; glyph: \"F\"; on_click: action(\"pick_file\") }\n",
            ),
        }
        out.push_str("    }\n");
    }
    out.push_str("}\n");
    out
}

pub fn file_pick_spec(page_id: &str) -> PickSpec {
    match page_id {
        "appearance-wallpaper" => PickSpec::new(PickMode::OpenFile, "Choose wallpaper")
            .filter(Filter::globs("Images & video", &["*.png", "*.jpg", "*.webp", "*.mp4"])),
        _ => PickSpec::new(PickMode::OpenFile, "Import configuration")
            .filter(Filter::globs("Config files", &["*.conf", "*.json", "*.toml"])),
    }
}

#[derive(Clone)]
pub struct SettingsModel {
    pub search: Signal<String>,
    pub active_tab: Signal<usize>,
    pub reset_dialog_open: Signal<bool>,
    pub flag: Signal<bool>,
    pub slider: Signal<f32>,
    pub number: Signal<f32>,
    pub minutes: Signal<f32>,
    pub chosen_file: Signal<String>,
}

impl Default for SettingsModel {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsModel {
    pub fn new() -> Self {
        SettingsModel {
            search: Signal::new(String::new()),
            active_tab: Signal::new(0),
            reset_dialog_open: Signal::new(false),
            flag: Signal::new(true),
            slider: Signal::new(0.5),
            number: Signal::new(14.0),
            minutes: Signal::new(22.0 * 60.0),
            chosen_file: Signal::new(String::new()),
        }
    }
}

impl Scope for SettingsModel {
    fn roots(&self) -> Vec<String> {
        vec!["s".to_owned()]
    }

    fn get(&self, path: &[String]) -> Option<Value> {
        match path {
            [r, f] if r == "s" => match f.as_str() {
                "search" => Some(Value::Text(self.search.get())),
                "tab" => Some(Value::Number(self.active_tab.get() as f64)),
                "reset_open" => Some(Value::Bool(self.reset_dialog_open.get())),
                "flag" => Some(Value::Bool(self.flag.get())),
                "slider" => Some(Value::Number(f64::from(self.slider.get()))),
                "number" => Some(Value::Number(f64::from(self.number.get()))),
                "minutes" => Some(Value::Number(f64::from(self.minutes.get()))),
                "chosen_file" => Some(Value::Text(self.chosen_file.get())),
                _ => None,
            },
            _ => None,
        }
    }
}

pub const SHELL_ACN: &str = r#"acn 0
Rect {
    width: 720
    height: 480
    color: #1e1e2e
    Column {
        left: 16
        top: 16
        spacing: 12
        Row {
            spacing: 12
            SearchField { width: 460; height: 34; text: s.search; placeholder: "Search 24 settings pages..." }
            IconButton { width: 34; height: 34; glyph: "R"; on_click: action("open_reset") }
        }
        Tabs {
            width: 680
            panel_height: 360
            labels: ["Appearance", "Behavior", "System"]
            current: s.tab
            Column {
                spacing: 10
                Text { text: "Appearance controls"; font_size: 15; font_weight: 600 }
                Slider { width: 260; value: s.slider }
                NumberSelector { value: s.number; min: 8; max: 32 }
                IconButton { width: 32; height: 32; glyph: "F"; on_click: action("pick_file") }
            }
            Column {
                spacing: 10
                Text { text: "Schedule & behavior"; font_size: 15; font_weight: 600 }
                Toggle { checked: s.flag }
                TimeSelector { minutes: s.minutes; minute_step: 5 }
            }
            Column {
                spacing: 10
                Text { text: "System diagnostics"; font_size: 15; font_weight: 600 }
                Checkbox { checked: s.flag; label: "Enable telemetry overlay" }
            }
        }
    }
    Dialog {
        open: s.reset_open
        title: "Reset all settings?"
        body: "This restores every page to default values."
        buttons: ["Cancel", "Reset"]
        primary: 1
        on_dismiss: action("close_reset")
        on_choose: action("confirm_reset")
    }
}
"#;

pub fn build_settings_shell(scene: &mut Scene, model: SettingsModel, actions: Rc<Actions>) -> Built {
    let theme = Theme::new();
    let tokens = theme.tokens;
    let registry =
        standard_registry().with_colors(move |name| theme.role(name)).with_scales(move |scale| tokens.scale(scale));
    let mut functions = Functions::standard();
    bind_actions(&mut functions, &actions);
    let doc = parse(SHELL_ACN).expect("valid settings shell markup");
    let root = scene.root();
    build(&doc, &registry, Rc::new(functions), Rc::new(model), scene, root).expect("build settings shell")
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut app = App::new()?;
    let model = SettingsModel::new();
    let actions = Actions::new("settings");
    let reset_open = model.reset_dialog_open.clone();
    actions.register(&["open_reset"], None, move |_, _| reset_open.set(true), || {});
    let reset_close = model.reset_dialog_open.clone();
    actions.register(&["close_reset"], None, move |_, _| reset_close.set(false), || {});
    let reset_model = model.clone();
    actions.register(
        &["confirm_reset"],
        None,
        move |_, _| {
            reset_model.reset_dialog_open.set(false);
            reset_model.slider.set(0.5);
            reset_model.number.set(14.0);
        },
        || {},
    );
    let chosen = model.chosen_file.clone();
    actions.register(
        &["pick_file"],
        None,
        move |_, _| {
            let spec = file_pick_spec("appearance-wallpaper");
            chosen.set(spec.title);
        },
        || {},
    );

    let mut built = None;
    app.window(
        WindowConfig::new("Settings").app_id("acanthus.probe.settings").size(720, 480).min_size(560, 380),
        |scene| {
            built = Some(build_settings_shell(scene, model.clone(), actions.clone()));
        },
    )?;
    app.run()?;
    drop(built);
    Ok(())
}

#[cfg(test)]
mod tests {
    use acanthus_app::testing::{Headless, Script};
    use acanthus_core::Vec2;
    use acanthus_scene::Fonts;

    use super::*;

    fn test_actions(model: &SettingsModel) -> Rc<Actions> {
        let actions = Actions::new("settings");
        let ro = model.reset_dialog_open.clone();
        actions.register(&["open_reset"], None, move |_, _| ro.set(true), || {});
        let rc = model.reset_dialog_open.clone();
        actions.register(&["close_reset"], None, move |_, _| rc.set(false), || {});
        let rm = model.clone();
        actions.register(&["confirm_reset"], None, move |_, _| rm.reset_dialog_open.set(false), || {});
        let cf = model.chosen_file.clone();
        actions.register(&["pick_file"], None, move |_, _| cf.set("selected.png".to_owned()), || {});
        actions
    }

    #[test]
    fn all_24_schema_generated_markup_pages_compile_cleanly() {
        let pages = settings_catalog();
        assert!(pages.len() >= 20, "expected at least 20 pages, got {}", pages.len());

        let theme = Theme::new();
        let tokens = theme.tokens;
        let registry =
            standard_registry().with_colors(move |name| theme.role(name)).with_scales(move |scale| tokens.scale(scale));
        let model = SettingsModel::new();
        let actions = test_actions(&model);

        for page in &pages {
            let src = generate_page_acn(page);
            let doc = parse(&src).unwrap_or_else(|e| panic!("page {} failed parse: {:?}", page.id, e));
            let mut functions = Functions::standard();
            bind_actions(&mut functions, &actions);
            let mut scene = Scene::new(Fonts::new());
            scene.set_viewport(Vec2::new(600.0, 400.0), 1.0);
            let root = scene.root();
            let _built = build(&doc, &registry, Rc::new(functions), Rc::new(model.clone()), &mut scene, root)
                .unwrap_or_else(|e| panic!("page {} failed compile: {:?}", page.id, e));
            assert!(!scene.frame().primitives.is_empty(), "page {} drew nothing", page.id);
        }
    }

    #[test]
    fn search_filters_across_titles_categories_and_controls_and_portal_spec_matches() {
        let pages = settings_catalog();
        assert_eq!(filter_pages(&pages, "").len(), pages.len());
        assert_eq!(filter_pages(&pages, "wireguard").len(), 1);
        assert!(filter_pages(&pages, "appearance").len() >= 5);
        assert_eq!(filter_pages(&pages, "fingerprint").len(), 1);

        let spec = file_pick_spec("appearance-wallpaper");
        assert_eq!(spec.mode, PickMode::OpenFile);
        assert_eq!(spec.filters.len(), 1);
    }

    #[test]
    fn settings_shell_renders_tabs_selectors_and_dialog_headlessly() {
        let Ok(headless) = Headless::new(720, 480, 1.0) else { return };
        let model = SettingsModel::new();
        let actions = test_actions(&model);
        let mut scene = Scene::new(Fonts::new());
        let _built = build_settings_shell(&mut scene, model.clone(), actions);
        let run = headless.run(&mut scene, &Script::new(), 50);
        assert!(run.image.painted() > 10_000);

        model.reset_dialog_open.set(true);
        let with_dialog = headless.run(&mut scene, &Script::new(), 250);
        assert!(with_dialog.drawn_frames() >= 2);
    }
}
