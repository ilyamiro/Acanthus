use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use acanthus_anim::Keep;
use acanthus_core::{Color, Signal};
use acanthus_scene::{Anchors, CursorShape, MouseArea, MouseButton, Node, NodeId, Scene};
use acanthus_services::platform::notifications::{CloseReason, Notification, Urgency};
use acanthus_services::platform::tray::{MenuEntry as TrayMenuEntry, MenuToggle, TrayItem, TrayMenu};
use acanthus_wayland::{Anchor, App, Layer, LayerConfig};
use acanthus_widgets::menu::{MenuEntry, MenuItem, MenuSpec, MenuStyle, Outcome, menu};

#[derive(Debug, Clone, PartialEq)]
pub struct OsdState {
    pub visible: bool,
    pub label: String,
    pub value: f32,
}

impl Default for OsdState {
    fn default() -> Self {
        OsdState { visible: false, label: "Volume".to_owned(), value: 0.5 }
    }
}

#[derive(Clone)]
pub struct NotifyModel {
    pub dnd: Signal<bool>,
    pub popups: Signal<Vec<Notification>>,
    pub history: Signal<Vec<Notification>>,
    pub osd: Signal<OsdState>,
    pub tray_items: Signal<Vec<TrayItem>>,
    pub tray_menu_open: Signal<bool>,
    pub dismissed: Rc<RefCell<Vec<(u32, CloseReason)>>>,
    pub invoked: Rc<RefCell<Vec<(u32, String)>>>,
    pub clicked_menu_ids: Rc<RefCell<Vec<i32>>>,
}

impl Default for NotifyModel {
    fn default() -> Self {
        Self::new()
    }
}

impl NotifyModel {
    pub fn new() -> Self {
        NotifyModel {
            dnd: Signal::new(false),
            popups: Signal::new(Vec::new()),
            history: Signal::new(Vec::new()),
            osd: Signal::new(OsdState::default()),
            tray_items: Signal::new(Vec::new()),
            tray_menu_open: Signal::new(false),
            dismissed: Rc::new(RefCell::new(Vec::new())),
            invoked: Rc::new(RefCell::new(Vec::new())),
            clicked_menu_ids: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn push_notification(&self, note: Notification) {
        if !note.transient {
            let mut hist = self.history.get_untracked();
            hist.push(note.clone());
            self.history.set(hist);
        }
        let allow_popup = !self.dnd.get_untracked() || note.urgency == Urgency::Critical;
        if allow_popup {
            let mut stack = self.popups.get_untracked();
            stack.retain(|existing| existing.id != note.id);
            stack.push(note);
            self.popups.set(stack);
        }
    }

    pub fn dismiss_popup(&self, id: u32, reason: CloseReason) {
        let mut stack = self.popups.get_untracked();
        stack.retain(|n| n.id != id);
        self.popups.set(stack);
        self.dismissed.borrow_mut().push((id, reason));
    }

    pub fn invoke_action(&self, id: u32, action_id: &str) {
        self.invoked.borrow_mut().push((id, action_id.to_owned()));
        let resident = self.popups.get_untracked().iter().find(|n| n.id == id).is_some_and(|n| n.resident);
        if !resident {
            self.dismiss_popup(id, CloseReason::Dismissed);
        }
    }

    pub fn show_osd(&self, label: impl Into<String>, value: f32) {
        self.osd.set(OsdState { visible: true, label: label.into(), value: value.clamp(0.0, 1.0) });
    }
}

pub fn tray_menu_to_widget_entries(tray_menu: &TrayMenu) -> Vec<MenuEntry> {
    tray_menu.entries.iter().map(convert_entry).collect()
}

fn convert_entry(entry: &TrayMenuEntry) -> MenuEntry {
    if entry.separator {
        return MenuEntry::Separator;
    }
    let id = entry.id.to_string();
    let mut item = if entry.has_children() {
        MenuItem::submenu(id, entry.text.clone())
    } else {
        MenuItem::action(id, entry.text.clone())
    };
    let enabled = Signal::new(entry.enabled);
    item = item.enabled(&enabled);
    if !matches!(entry.toggle, MenuToggle::None) {
        let checked = Signal::new(entry.checked);
        item = item.checked(&checked);
    }
    MenuEntry::Item(item)
}

pub struct BuiltNotify {
    pub menu_node: NodeId,
    pub _keep: Keep,
}

pub fn build_notify_scene(scene: &mut Scene, model: NotifyModel, sample_menu: &TrayMenu) -> BuiltNotify {
    let mut keep = Keep::default();
    let root = scene.root();

    let stack = scene
        .add(root, Node::column(8.0).anchors(Anchors { top: Some(16.0), right: Some(16.0), ..Default::default() }));
    for note in model.popups.get_untracked() {
        let accent = match note.urgency {
            Urgency::Critical => Color::hex(0xf38ba8),
            Urgency::Normal => Color::hex(0x89b4fa),
            Urgency::Low => Color::hex(0x6c7086),
        };
        let dismiss_model = model.clone();
        let note_id = note.id;
        let card = scene.add(
            stack,
            Node::rect()
                .size(300.0, 74.0)
                .radius(12.0)
                .color(Color::hex(0x1e1e2e))
                .border(1.5, accent)
                .mouse(MouseArea::new().on_click(move |btn| {
                    if btn == MouseButton::Right {
                        dismiss_model.dismiss_popup(note_id, CloseReason::Dismissed);
                    }
                }))
                .cursor(CursorShape::Pointer),
        );
        let col = scene
            .add(card, Node::column(4.0).anchors(Anchors { left: Some(12.0), top: Some(10.0), ..Default::default() }));
        scene.add(col, Node::text(note.summary.clone()).font_size(13.0).font_weight(600).color(Color::hex(0xcdd6f4)));
        scene.add(col, Node::text(note.body.clone()).font_size(11.0).color(Color::hex(0xa6adc8)));
    }

    let osd_visible = {
        let osd = model.osd.clone();
        keep.derive(move || osd.get().visible)
    };
    let osd_label = {
        let osd = model.osd.clone();
        keep.derive(move || format!("{} {}%", osd.get().label, (osd.get().value * 100.0).round() as i32))
    };
    let osd_fill_w = {
        let osd = model.osd.clone();
        keep.derive(move || 180.0 * osd.get().value.clamp(0.0, 1.0))
    };
    let osd_pill = scene.add(
        root,
        Node::rect()
            .size(220.0, 52.0)
            .radius(14.0)
            .color(Color::hex(0x1e1e2e).with_alpha(0.95))
            .border(1.0, Color::hex(0x45475a))
            .anchors(Anchors { bottom: Some(24.0), h_center: true, ..Default::default() })
            .visible(&osd_visible),
    );
    let osd_col = scene.add(osd_pill, Node::column(6.0).anchors(Anchors::center()));
    scene.add(osd_col, Node::text(osd_label).font_size(12.0).color(Color::hex(0xcdd6f4)));
    let track = scene.add(osd_col, Node::rect().size(180.0, 6.0).radius(3.0).color(Color::hex(0x313244)));
    scene.add(track, Node::rect().width(&osd_fill_w).height(6.0).radius(3.0).color(Color::hex(0x89b4fa)));

    let entries = tray_menu_to_widget_entries(sample_menu);
    let click_model = model.clone();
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
                min_width: 150.0,
                shadow: Color::hex(0x11111b).with_alpha(0.35),
                shadow_blur: 14.0,
            },
            open: model.tray_menu_open.clone(),
            on_outcome: Rc::new(move |outcome| match outcome {
                Outcome::Run(id_str) => {
                    if let Ok(id) = id_str.parse::<i32>() {
                        click_model.clicked_menu_ids.borrow_mut().push(id);
                    }
                    click_model.tray_menu_open.set(false);
                }
                Outcome::Close => click_model.tray_menu_open.set(false),
                _ => {}
            }),
        },
    );

    BuiltNotify { menu_node: built_menu.node, _keep: keep }
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut app = App::new()?;
    let model = NotifyModel::new();
    let sample_menu = TrayMenu::default();
    let mut keeps = Vec::new();
    app.per_output(
        |_| {
            LayerConfig::new("probe-notify")
                .layer(Layer::Overlay)
                .anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT)
                .exclusive_zone(-1)
        },
        move |scene, _| {
            keeps.push(build_notify_scene(scene, model.clone(), &sample_menu));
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

    fn sample_note(id: u32, urgency: Urgency) -> Notification {
        Notification {
            id,
            app_name: "Mail".to_owned(),
            summary: format!("Message #{id}"),
            body: "New notification body".to_owned(),
            urgency,
            ..Notification::default()
        }
    }

    fn sample_dbusmenu() -> TrayMenu {
        TrayMenu {
            key: ":1.42/StatusNotifierItem".to_owned(),
            entries: vec![
                TrayMenuEntry {
                    id: 10,
                    text: "Show window".to_owned(),
                    enabled: true,
                    toggle: MenuToggle::None,
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry {
                    id: 11,
                    text: "Auto-start".to_owned(),
                    enabled: true,
                    toggle: MenuToggle::Check,
                    checked: true,
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry { id: 12, separator: true, ..TrayMenuEntry::default() },
                TrayMenuEntry { id: 13, text: "Quit".to_owned(), enabled: true, ..TrayMenuEntry::default() },
            ],
        }
    }

    #[test]
    fn dnd_suppresses_normal_popups_but_preserves_history_and_allows_critical() {
        let model = NotifyModel::new();
        model.push_notification(sample_note(1, Urgency::Normal));
        assert_eq!(model.popups.get_untracked().len(), 1);
        assert_eq!(model.history.get_untracked().len(), 1);

        model.dnd.set(true);
        model.push_notification(sample_note(2, Urgency::Normal));
        assert_eq!(model.popups.get_untracked().len(), 1, "DND must suppress normal popup");
        assert_eq!(model.history.get_untracked().len(), 2, "history still records DND notification");

        model.push_notification(sample_note(3, Urgency::Critical));
        assert_eq!(model.popups.get_untracked().len(), 2, "critical notification must bypass DND");

        model.invoke_action(3, "reply");
        assert_eq!(model.invoked.borrow().as_slice(), &[(3, "reply".to_owned())]);
        assert_eq!(model.popups.get_untracked().len(), 1);
    }

    #[test]
    fn dbusmenu_adapter_maps_entries_and_dispatches_menu_click_id() {
        let model = NotifyModel::new();
        model.tray_menu_open.set(true);
        let dbus_menu = sample_dbusmenu();
        let entries = tray_menu_to_widget_entries(&dbus_menu);
        assert_eq!(entries.len(), 4);
        assert!(matches!(entries[2], MenuEntry::Separator));

        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(640.0, 480.0), 1.0);
        let built = build_notify_scene(&mut scene, model.clone(), &dbus_menu);
        acanthus_anim::tick(0.5);
        scene.frame();

        scene.set_focus(Some(built.menu_node));
        scene.key_event(&KeyEvent::new(Key::Down));
        scene.key_event(&KeyEvent::new(Key::Down));
        scene.key_event(&KeyEvent::new(Key::Enter));
        assert_eq!(model.clicked_menu_ids.borrow().as_slice(), &[11]);
        assert!(!model.tray_menu_open.get_untracked());
    }

    #[test]
    fn headless_renders_notification_stack_and_osd_pill() {
        let Ok(headless) = Headless::new(640, 360, 1.0) else { return };
        let model = NotifyModel::new();
        model.push_notification(sample_note(1, Urgency::Normal));
        model.push_notification(sample_note(2, Urgency::Critical));
        model.show_osd("Brightness", 0.72);
        let dbus_menu = sample_dbusmenu();
        let mut scene = Scene::new(Fonts::new());
        let _built = build_notify_scene(&mut scene, model, &dbus_menu);
        let run = headless.run(&mut scene, &Script::new(), 50);
        assert!(run.image.painted() > 10_000);
    }
}
