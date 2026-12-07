use std::cell::Cell;
use std::error::Error;

use acanthus_anim::Keep;
use acanthus_core::{Color, Rect, Signal, Vec2};
use acanthus_scene::{Anchors, CursorShape, Node, NodeId, PointerEvent, PointerPhase, Scene};
use acanthus_wayland::{Anchor, App, Layer, LayerConfig};
use acanthus_widgets::chart::{LineChart, line_chart};

pub const GRID_STEP: f32 = 16.0;
pub const MIN_WIDTH: f32 = 192.0;
pub const MIN_HEIGHT: f32 = 128.0;

pub fn snap_to_grid(value: f32, step: f32) -> f32 {
    if step <= 0.0 {
        return value;
    }
    (value / step).round() * step
}

pub fn clamp_widget_rect(rect: Rect, viewport: Vec2) -> Rect {
    let w = snap_to_grid(rect.w, GRID_STEP).clamp(MIN_WIDTH, viewport.x.max(MIN_WIDTH));
    let h = snap_to_grid(rect.h, GRID_STEP).clamp(MIN_HEIGHT, viewport.y.max(MIN_HEIGHT));
    let x = snap_to_grid(rect.x, GRID_STEP).clamp(0.0, (viewport.x - w).max(0.0));
    let y = snap_to_grid(rect.y, GRID_STEP).clamp(0.0, (viewport.y - h).max(0.0));
    Rect::new(x, y, w, h)
}

#[derive(Clone)]
pub struct DesktopWidgetModel {
    pub x: Signal<f32>,
    pub y: Signal<f32>,
    pub width: Signal<f32>,
    pub height: Signal<f32>,
    pub editing: Signal<bool>,
    pub samples: Signal<Vec<f32>>,
}

impl Default for DesktopWidgetModel {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopWidgetModel {
    pub fn new() -> Self {
        DesktopWidgetModel {
            x: Signal::new(64.0),
            y: Signal::new(64.0),
            width: Signal::new(288.0),
            height: Signal::new(160.0),
            editing: Signal::new(false),
            samples: Signal::new(vec![18.0, 24.0, 42.0, 38.0, 56.0, 62.0, 48.0, 71.0, 65.0, 52.0]),
        }
    }

    pub fn rect(&self) -> Rect {
        Rect::new(
            self.x.get_untracked(),
            self.y.get_untracked(),
            self.width.get_untracked(),
            self.height.get_untracked(),
        )
    }

    pub fn set_clamped(&self, rect: Rect, viewport: Vec2) {
        let clamped = clamp_widget_rect(rect, viewport);
        self.x.set(clamped.x);
        self.y.set(clamped.y);
        self.width.set(clamped.w);
        self.height.set(clamped.h);
    }
}

pub struct BuiltDesktopWidget {
    pub card: NodeId,
    pub drag_bar: NodeId,
    pub resize_grip: NodeId,
    pub _keep: Keep,
}

pub fn build_desktop_widget(scene: &mut Scene, model: DesktopWidgetModel) -> BuiltDesktopWidget {
    let mut keep = Keep::default();
    let root = scene.root();
    let viewport = scene.viewport();

    let border_color = {
        let editing = model.editing.clone();
        keep.derive(move || if editing.get() { Color::hex(0x89b4fa) } else { Color::hex(0x45475a) })
    };

    let card = scene.add(
        root,
        Node::rect()
            .x(model.x.clone())
            .y(model.y.clone())
            .width(model.width.clone())
            .height(model.height.clone())
            .radius(14.0)
            .color(Color::hex(0x1e1e2e).with_alpha(0.88))
            .border(1.5, &border_color),
    );

    let drag_model = model.clone();
    let drag_vp = viewport.clone();
    let dragging = Cell::new(false);
    let drag_origin = Cell::new((0.0f32, 0.0f32, 0.0f32, 0.0f32));
    let drag_bar = scene.add(
        card,
        Node::rect()
            .anchors(Anchors { left: Some(0.0), right: Some(0.0), top: Some(0.0), ..Default::default() })
            .height(28.0)
            .radius(12.0)
            .color(Color::hex(0x313244))
            .cursor(CursorShape::Grab)
            .on_pointer(move |ev: PointerEvent| {
                if !drag_model.editing.get_untracked() {
                    return;
                }
                match ev.phase {
                    PointerPhase::Press => {
                        dragging.set(true);
                        drag_origin.set((
                            drag_model.x.get_untracked(),
                            drag_model.y.get_untracked(),
                            ev.position.x,
                            ev.position.y,
                        ));
                    }
                    PointerPhase::Drag if dragging.get() => {
                        let (ox, oy, px, py) = drag_origin.get();
                        let next = Rect::new(
                            ox + (ev.position.x - px),
                            oy + (ev.position.y - py),
                            drag_model.width.get_untracked(),
                            drag_model.height.get_untracked(),
                        );
                        drag_model.set_clamped(next, drag_vp.get_untracked());
                    }
                    PointerPhase::Release => dragging.set(false),
                    _ => {}
                }
            }),
    );
    scene.add(
        drag_bar,
        Node::text("CPU telemetry").font_size(12.0).font_weight(600).color(Color::hex(0xcdd6f4)).anchors(Anchors {
            left: Some(12.0),
            v_center: true,
            ..Default::default()
        }),
    );

    let graph_holder =
        scene.add(card, Node::item().anchors(Anchors { left: Some(12.0), top: Some(36.0), ..Default::default() }));
    line_chart(
        scene,
        graph_holder,
        LineChart {
            values: model.samples.clone(),
            color: Signal::new(Color::hex(0x89b4fa)),
            grid_color: Signal::new(Color::hex(0x45475a).with_alpha(0.5)),
            min: Signal::new(0.0),
            max: Signal::new(100.0),
            width: 260.0,
            height: 96.0,
            thickness: 2.0,
            fill: 0.25,
            grid: 4,
        },
    );

    let resize_model = model.clone();
    let resize_vp = viewport;
    let resizing = Cell::new(false);
    let resize_origin = Cell::new((0.0f32, 0.0f32, 0.0f32, 0.0f32));
    let resize_grip = scene.add(
        card,
        Node::rect()
            .size(16.0, 16.0)
            .radius(4.0)
            .color(Color::hex(0x89b4fa))
            .anchors(Anchors { right: Some(4.0), bottom: Some(4.0), ..Default::default() })
            .visible(model.editing.clone())
            .cursor(CursorShape::ResizeAll)
            .on_pointer(move |ev: PointerEvent| {
                if !resize_model.editing.get_untracked() {
                    return;
                }
                match ev.phase {
                    PointerPhase::Press => {
                        resizing.set(true);
                        resize_origin.set((
                            resize_model.width.get_untracked(),
                            resize_model.height.get_untracked(),
                            ev.position.x,
                            ev.position.y,
                        ));
                    }
                    PointerPhase::Drag if resizing.get() => {
                        let (ow, oh, px, py) = resize_origin.get();
                        let next = Rect::new(
                            resize_model.x.get_untracked(),
                            resize_model.y.get_untracked(),
                            ow + (ev.position.x - px),
                            oh + (ev.position.y - py),
                        );
                        resize_model.set_clamped(next, resize_vp.get_untracked());
                    }
                    PointerPhase::Release => resizing.set(false),
                    _ => {}
                }
            }),
    );

    BuiltDesktopWidget { card, drag_bar, resize_grip, _keep: keep }
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut app = App::new()?;
    let model = DesktopWidgetModel::new();
    let mut keeps = Vec::new();
    app.per_output(
        |_| {
            LayerConfig::new("probe-desktop-widget")
                .layer(Layer::Background)
                .anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT)
                .exclusive_zone(-1)
        },
        move |scene, _| {
            keeps.push(build_desktop_widget(scene, model.clone()));
        },
    );
    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use acanthus_app::testing::{Headless, Script};
    use acanthus_scene::{Fonts, MouseButton};

    use super::*;

    #[test]
    fn grid_snap_and_clamp_enforces_step_and_minimum_size() {
        assert_eq!(snap_to_grid(25.0, 16.0), 32.0);
        let r = clamp_widget_rect(Rect::new(-10.0, 700.0, 100.0, 50.0), Vec2::new(800.0, 600.0));
        assert_eq!(r.x, 0.0);
        assert_eq!(r.w, MIN_WIDTH);
        assert_eq!(r.h, MIN_HEIGHT);
        assert_eq!(r.y, 600.0 - MIN_HEIGHT);
    }

    #[test]
    fn drag_and_resize_redactor_moves_and_resizes_only_when_editing() {
        let model = DesktopWidgetModel::new();
        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(800.0, 600.0), 1.0);
        let built = build_desktop_widget(&mut scene, model.clone());
        scene.frame();

        let bar_g = scene.geometry(built.drag_bar).unwrap();
        scene.pointer_motion_at(Vec2::new(bar_g.x + 10.0, bar_g.y + 10.0), 0.0);
        scene.pointer_button_at(MouseButton::Left, true, 0.0);
        scene.pointer_motion_at(Vec2::new(bar_g.x + 58.0, bar_g.y + 42.0), 0.1);
        scene.pointer_button_at(MouseButton::Left, false, 0.1);
        assert_eq!(model.x.get_untracked(), 64.0, "locked widget must not move");

        model.editing.set(true);
        scene.frame();
        scene.pointer_motion_at(Vec2::new(bar_g.x + 10.0, bar_g.y + 10.0), 0.2);
        scene.pointer_button_at(MouseButton::Left, true, 0.2);
        scene.pointer_motion_at(Vec2::new(bar_g.x + 58.0, bar_g.y + 42.0), 0.3);
        scene.pointer_button_at(MouseButton::Left, false, 0.3);
        assert_eq!(model.x.get_untracked(), 112.0);
        assert_eq!(model.y.get_untracked(), 96.0);
        scene.frame();

        let grip_g = scene.geometry(built.resize_grip).unwrap();
        scene.pointer_motion_at(Vec2::new(grip_g.x + 6.0, grip_g.y + 6.0), 0.4);
        scene.pointer_button_at(MouseButton::Left, true, 0.4);
        scene.pointer_motion_at(Vec2::new(grip_g.x + 38.0, grip_g.y + 22.0), 0.5);
        scene.pointer_button_at(MouseButton::Left, false, 0.5);
        assert_eq!(model.width.get_untracked(), 320.0);
        assert_eq!(model.height.get_untracked(), 176.0);
    }

    #[test]
    fn headless_desktop_widget_renders_custom_graph() {
        let Ok(headless) = Headless::new(480, 320, 1.0) else { return };
        let model = DesktopWidgetModel::new();
        let mut scene = Scene::new(Fonts::new());
        let _built = build_desktop_widget(&mut scene, model.clone());
        let run = headless.run(&mut scene, &Script::new(), 50);
        assert!(run.image.painted() > 5_000);
    }
}
