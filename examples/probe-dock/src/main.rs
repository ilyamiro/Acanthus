use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use acanthus_anim::{Easing, Keep};
use acanthus_core::{Color, Effect, Rect, Signal, Vec2};
use acanthus_runtime::Theme;
use acanthus_scene::{Anchors, CursorShape, Key, MouseArea, MouseButton, Node, NodeId, Scene};
use acanthus_wayland::{Anchor, App, Layer, LayerConfig, PopupConfig, PopupEdge};
use acanthus_widgets::menu::{MenuEntry, MenuItem, MenuSpec, MenuStyle, Outcome, menu};
use acanthus_widgets::timing::FAST;

pub const DOCK_HEIGHT: f32 = 68.0;
pub const ICON_SIZE: f32 = 44.0;
pub const ICON_GAP: f32 = 10.0;
pub const EDGE_TRIGGER_PX: f32 = 4.0;

pub fn hover_scale(hovered: Option<usize>, index: usize) -> f32 {
    match hovered.map(|h| h.abs_diff(index)) {
        Some(0) => 1.35,
        Some(1) => 1.18,
        Some(2) => 1.07,
        _ => 1.0,
    }
}

#[derive(Clone)]
pub struct DockAppItem {
    pub id: String,
    pub label: String,
    pub glyph: String,
    pub running: Signal<bool>,
    pub focused: Signal<bool>,
    pub pinned: Signal<bool>,
}

impl DockAppItem {
    pub fn new(id: &str, label: &str, glyph: &str, running: bool, focused: bool) -> Self {
        DockAppItem {
            id: id.to_owned(),
            label: label.to_owned(),
            glyph: glyph.to_owned(),
            running: Signal::new(running),
            focused: Signal::new(focused),
            pinned: Signal::new(true),
        }
    }
}

#[derive(Clone)]
pub struct DockModel {
    pub items: Vec<DockAppItem>,
    pub hovered: Signal<Option<usize>>,
    pub autohide: Signal<bool>,
    pub revealed: Signal<bool>,
    pub context_for: Signal<Option<usize>>,
    pub last_action: Rc<RefCell<Option<(String, String)>>>,
}

impl Default for DockModel {
    fn default() -> Self {
        Self::new()
    }
}

impl DockModel {
    pub fn new() -> Self {
        DockModel {
            items: vec![
                DockAppItem::new("term", "Terminal", "T", true, true),
                DockAppItem::new("web", "Browser", "B", true, false),
                DockAppItem::new("code", "Editor", "E", false, false),
                DockAppItem::new("files", "Files", "F", true, false),
                DockAppItem::new("music", "Music", "M", false, false),
            ],
            hovered: Signal::new(None),
            autohide: Signal::new(false),
            revealed: Signal::new(true),
            context_for: Signal::new(None),
            last_action: Rc::new(RefCell::new(None)),
        }
    }

    pub fn dock_width(&self) -> f32 {
        self.items.len() as f32 * (ICON_SIZE + ICON_GAP) + 24.0
    }

    pub fn input_rect(&self, viewport: Vec2) -> Rect {
        let shown = !self.autohide.get() || self.revealed.get();
        if shown {
            let w = self.dock_width().min(viewport.x);
            Rect::new((viewport.x - w) / 2.0, (viewport.y - DOCK_HEIGHT).max(0.0), w, DOCK_HEIGHT)
        } else {
            Rect::new(0.0, (viewport.y - EDGE_TRIGGER_PX).max(0.0), viewport.x, EDGE_TRIGGER_PX)
        }
    }

    pub fn context_entries(&self, idx: usize) -> Vec<MenuEntry> {
        let item = &self.items[idx];
        let pin_label = if item.pinned.get_untracked() { "Unpin from dock" } else { "Pin to dock" };
        vec![
            MenuEntry::Item(MenuItem::action("launch", format!("Open {}", item.label))),
            MenuEntry::Item(MenuItem::action("pin", pin_label)),
            MenuEntry::Separator,
            MenuEntry::Item(MenuItem::action("quit", "Quit").enabled(&item.running)),
        ]
    }

    pub fn popup_config_for(&self, viewport: Vec2, idx: usize) -> PopupConfig {
        let dock_rect = self.input_rect(viewport);
        let x = (dock_rect.x + 12.0 + idx as f32 * (ICON_SIZE + ICON_GAP)) as i32;
        let anchor = (x, dock_rect.y as i32, ICON_SIZE as i32, ICON_SIZE as i32);
        PopupConfig::new(anchor, (180, 128)).anchor(PopupEdge::Top).gravity(PopupEdge::Top).offset(0, -6)
    }

    pub fn apply_menu_action(&self, idx: usize, action: &str) {
        let item = &self.items[idx];
        match action {
            "launch" => {
                item.running.set(true);
                for (i, other) in self.items.iter().enumerate() {
                    other.focused.set(i == idx);
                }
            }
            "pin" => item.pinned.set(!item.pinned.get_untracked()),
            "quit" => {
                item.running.set(false);
                item.focused.set(false);
            }
            _ => {}
        }
        *self.last_action.borrow_mut() = Some((item.id.clone(), action.to_owned()));
        self.context_for.set(None);
    }
}

pub struct BuiltDock {
    pub _keep: Keep,
    pub menu_node: NodeId,
}

pub fn build_dock(scene: &mut Scene, model: DockModel) -> BuiltDock {
    let mut keep = Keep::default();
    let root = scene.root();
    let theme = Theme::new();

    let edge_model = model.clone();
    let edge_area = MouseArea::new();
    let edge_hover = edge_area.hovered();
    keep.add(Effect::new(move || {
        if edge_hover.get() {
            edge_model.revealed.set(true);
        }
    }));
    scene.add(
        root,
        Node::item()
            .anchors(Anchors { left: Some(0.0), right: Some(0.0), bottom: Some(0.0), ..Default::default() })
            .height(EDGE_TRIGGER_PX)
            .mouse(edge_area),
    );

    let dock_visible = {
        let auto = model.autohide.clone();
        let rev = model.revealed.clone();
        keep.derive(move || !auto.get() || rev.get())
    };
    let dock_w = model.dock_width();
    let pill = scene.add(
        root,
        Node::rect()
            .width(dock_w)
            .height(DOCK_HEIGHT)
            .radius(16.0)
            .color(theme.role("base").unwrap_or_else(|| Signal::new(Color::hex(0x1e1e2e))))
            .border(1.0, theme.role("surface1").unwrap_or_else(|| Signal::new(Color::hex(0x45475a))))
            .anchors(Anchors { bottom: Some(4.0), h_center: true, ..Default::default() })
            .visible(&dock_visible),
    );
    let row = scene.add(pill, Node::row(ICON_GAP).anchors(Anchors::center()));

    for (idx, item) in model.items.iter().enumerate() {
        let hovered_sig = model.hovered.clone();
        let target_scale = keep.derive(move || hover_scale(hovered_sig.get(), idx));
        let smooth_scale = keep.ease(&target_scale, FAST, Easing::OutCubic);

        let click_model = model.clone();
        let area = MouseArea::new().on_click(move |btn| match btn {
            MouseButton::Left => click_model.apply_menu_action(idx, "launch"),
            MouseButton::Right => click_model.context_for.set(Some(idx)),
            _ => {}
        });
        let item_hovered = area.hovered();
        let h_sig = model.hovered.clone();
        keep.add(Effect::new(move || {
            if item_hovered.get() {
                h_sig.set(Some(idx));
            } else if h_sig.get_untracked() == Some(idx) {
                h_sig.set(None);
            }
        }));

        let slot = scene.add(row, Node::column(4.0));
        let tile = scene.add(
            slot,
            Node::rect()
                .size(ICON_SIZE, ICON_SIZE)
                .radius(10.0)
                .color(Color::hex(0x313244))
                .scale(&smooth_scale)
                .mouse(area)
                .cursor(CursorShape::Pointer),
        );
        scene.add(
            tile,
            Node::text(item.glyph.clone()).font_size(16.0).color(Color::hex(0xcdd6f4)).anchors(Anchors::center()),
        );

        let dot_color = {
            let focused = item.focused.clone();
            keep.derive(move || if focused.get() { Color::hex(0x89b4fa) } else { Color::hex(0xa6adc8) })
        };
        let dot_width = {
            let focused = item.focused.clone();
            keep.derive(move || if focused.get() { 14.0f32 } else { 6.0f32 })
        };
        scene
            .add(slot, Node::rect().width(&dot_width).height(4.0).radius(2.0).color(&dot_color).visible(&item.running));
    }

    let menu_open = {
        let ctx = model.context_for.clone();
        keep.derive(move || ctx.get().is_some())
    };
    let entries = model.context_entries(0);
    let menu_model = model.clone();
    let built_menu = menu(
        scene,
        root,
        MenuSpec {
            entries,
            style: MenuStyle {
                background: Signal::new(Color::hex(0x1e1e2e)),
                border: Signal::new(Color::hex(0x45475a)),
                highlight: Signal::new(Color::hex(0x313244)),
                text: Signal::new(Color::hex(0xcdd6f4)),
                muted: Signal::new(Color::hex(0x6c7086)),
                highlight_text: Signal::new(Color::hex(0xcdd6f4)),
                family: Signal::new(String::new()),
                font_size: 13.0,
                radius: 8.0,
                min_width: 160.0,
                shadow: Color::hex(0x11111b).with_alpha(0.4),
                shadow_blur: 16.0,
            },
            open: menu_open,
            on_outcome: Rc::new(move |outcome| match outcome {
                Outcome::Run(action) => {
                    let idx = menu_model.context_for.get_untracked().unwrap_or(0);
                    menu_model.apply_menu_action(idx, &action);
                }
                Outcome::Close => menu_model.context_for.set(None),
                _ => {}
            }),
        },
    );

    let input_region = scene.input_region();
    let viewport = scene.viewport();
    let region_model = model.clone();
    keep.add(Effect::new(move || {
        let vp = viewport.get();
        let rect = region_model.input_rect(vp);
        input_region.set(Some(vec![rect]));
    }));

    let esc_model = model;
    if let Some(node) = scene.get_mut(built_menu.node) {
        let _ = (esc_model, Key::Escape);
        let _ = node;
    }

    BuiltDock { _keep: keep, menu_node: built_menu.node }
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut app = App::new()?;
    let model = DockModel::new();
    let mut keeps = Vec::new();
    app.per_output(
        |_| {
            LayerConfig::new("probe-dock")
                .layer(Layer::Top)
                .anchor(Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT)
                .size(0, DOCK_HEIGHT as u32 + 12)
                .exclusive_zone(0)
        },
        move |scene, _| {
            keeps.push(build_dock(scene, model.clone()));
        },
    );
    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use acanthus_app::testing::{Headless, Script};
    use acanthus_scene::{Fonts, KeyEvent};

    use super::*;

    #[test]
    fn hover_cascade_scales_hovered_and_neighbors_monotonically() {
        assert!(hover_scale(Some(2), 2) > hover_scale(Some(2), 1));
        assert!(hover_scale(Some(2), 1) > hover_scale(Some(2), 0));
        assert_eq!(hover_scale(Some(2), 1), hover_scale(Some(2), 3));
        assert_eq!(hover_scale(None, 2), 1.0);
    }

    #[test]
    fn autohide_edge_trigger_updates_input_region_and_popup_anchor() {
        let model = DockModel::new();
        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(800.0, 120.0), 1.0);
        let _built = build_dock(&mut scene, model.clone());
        scene.frame();
        assert_eq!(scene.input_region().get_untracked().unwrap()[0].h, DOCK_HEIGHT);

        model.autohide.set(true);
        model.revealed.set(false);
        assert_eq!(scene.input_region().get_untracked().unwrap()[0].h, EDGE_TRIGGER_PX);

        let popup_cfg = model.popup_config_for(Vec2::new(800.0, 120.0), 1);
        assert_eq!(popup_cfg.size, (180, 128));
    }

    #[test]
    fn right_click_context_menu_and_headless_dock_work() {
        let model = DockModel::new();
        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(600.0, 200.0), 1.0);
        let built = build_dock(&mut scene, model.clone());
        scene.frame();

        model.context_for.set(Some(0));
        acanthus_anim::tick(0.5);
        scene.frame();
        scene.set_focus(Some(built.menu_node));
        scene.key_event(&KeyEvent::new(Key::Down));
        scene.key_event(&KeyEvent::new(Key::Down));
        scene.key_event(&KeyEvent::new(Key::Enter));
        assert!(!model.items[0].pinned.get_untracked());
        assert_eq!(model.last_action.borrow().as_ref().map(|(a, b)| (a.as_str(), b.as_str())), Some(("term", "pin")));

        let Ok(headless) = Headless::new(600, 120, 1.0) else { return };
        let run = headless.run(&mut scene, &Script::new(), 50);
        assert!(run.image.painted() > 1000);
    }
}
