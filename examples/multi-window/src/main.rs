use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use acanthus_anim::Keep;
use acanthus_core::{Color, Signal};
use acanthus_scene::{Node, Scene};
use acanthus_wayland::{App, Decorations, WindowCommand, WindowConfig, WindowState};
use acanthus_widgets::titlebar::{TitleBarAction, TitleBarSpec, TitleBarTokens, title_bar};

const TITLE_HEIGHT: f32 = 36.0;

fn tokens() -> TitleBarTokens {
    TitleBarTokens {
        font_family: Signal::new(String::new()),
        fill: Signal::new(Color::hex(0x1e1e2e)),
        text: Signal::new(Color::hex(0xcdd6f4)),
        muted: Signal::new(Color::hex(0x313244)),
        border: Signal::new(Color::hex(0x45475a)),
        danger: Signal::new(Color::hex(0xf38ba8)),
    }
}

fn action_to_command(action: TitleBarAction, state: &Signal<WindowState>) -> WindowCommand {
    match action {
        TitleBarAction::Move => WindowCommand::Move,
        TitleBarAction::ToggleMaximize => {
            if state.get_untracked().maximized {
                WindowCommand::Unmaximize
            } else {
                WindowCommand::Maximize
            }
        }
        TitleBarAction::Minimize => WindowCommand::Minimize,
        TitleBarAction::Close => WindowCommand::Close,
    }
}

fn build_window_scene(
    scene: &mut Scene,
    title: &str,
    width: f32,
    height: f32,
    counter: &Signal<i32>,
    maximized: &Signal<bool>,
    on_action: Rc<RefCell<dyn FnMut(TitleBarAction)>>,
) -> Keep {
    let mut keep = Keep::default();
    let root = scene.root();
    let body = scene.add(root, Node::rect().width(width).height(height).color(Color::hex(0x181825)));
    title_bar(
        scene,
        body,
        &mut keep,
        TitleBarSpec {
            title: Signal::new(title.to_owned()),
            width: Signal::new(width),
            height: TITLE_HEIGHT,
            maximized: maximized.clone(),
            tokens: tokens(),
            on_action,
        },
    );
    let label = {
        let counter = counter.clone();
        keep.derive(move || format!("Shared counter: {}", counter.get()))
    };
    scene.add(body, Node::text(&label).x(16.0).y(TITLE_HEIGHT + 20.0).font_size(16.0).color(Color::hex(0xcdd6f4)));
    keep
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut app = App::new()?;
    let handle = app.handle();
    let counter = Signal::new(0_i32);
    let mut keeps = Vec::new();

    for (title, app_id, size) in [
        ("Primary window", "acanthus-multi-primary", (520_u32, 340_u32)),
        ("Inspector window", "acanthus-multi-inspector", (360_u32, 260_u32)),
    ] {
        let config = WindowConfig::new(title)
            .app_id(app_id)
            .size(size.0, size.1)
            .min_size(280, 180)
            .decorations(Decorations::Client);
        let id_slot: Rc<RefCell<Option<acanthus_wayland::SurfaceId>>> = Rc::new(RefCell::new(None));
        let state_slot: Rc<RefCell<Option<Signal<WindowState>>>> = Rc::new(RefCell::new(None));
        let maximized = Signal::new(false);
        let h = handle.clone();
        let id_ref = id_slot.clone();
        let state_ref = state_slot.clone();
        let on_action: Rc<RefCell<dyn FnMut(TitleBarAction)>> = Rc::new(RefCell::new(move |action| {
            if let (Some(id), Some(state)) = (*id_ref.borrow(), state_ref.borrow().as_ref()) {
                h.window_command(id, action_to_command(action, state));
            }
        }));
        let c = counter.clone();
        let m = maximized.clone();
        let mut built_keep = None;
        let (surface_id, state) = app.window(config, |scene| {
            built_keep = Some(build_window_scene(scene, title, size.0 as f32, size.1 as f32, &c, &m, on_action));
        })?;
        if let Some(keep) = built_keep {
            keeps.push(keep);
        }
        *id_slot.borrow_mut() = Some(surface_id);
        *state_slot.borrow_mut() = Some(state);
    }

    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use acanthus_core::Vec2;
    use acanthus_scene::{Fonts, MouseButton};

    #[test]
    fn two_windows_share_reactive_state_and_emit_window_commands() {
        let counter = Signal::new(1_i32);
        let state_a = Signal::new(WindowState::default());
        let state_b = Signal::new(WindowState { maximized: true, ..WindowState::default() });
        let cmds_a: Rc<RefCell<Vec<WindowCommand>>> = Rc::new(RefCell::new(Vec::new()));
        let cmds_b: Rc<RefCell<Vec<WindowCommand>>> = Rc::new(RefCell::new(Vec::new()));

        let mut scene_a = Scene::new(Fonts::new());
        let mut scene_b = Scene::new(Fonts::new());
        let _keep_a = build_window_scene(
            &mut scene_a,
            "Primary",
            400.0,
            240.0,
            &counter,
            &Signal::new(false),
            Rc::new(RefCell::new({
                let (cmds, state) = (cmds_a.clone(), state_a.clone());
                move |action| cmds.borrow_mut().push(action_to_command(action, &state))
            })),
        );
        let _keep_b = build_window_scene(
            &mut scene_b,
            "Inspector",
            320.0,
            200.0,
            &counter,
            &Signal::new(true),
            Rc::new(RefCell::new({
                let (cmds, state) = (cmds_b.clone(), state_b.clone());
                move |action| cmds.borrow_mut().push(action_to_command(action, &state))
            })),
        );

        scene_a.set_viewport(Vec2::new(400.0, 240.0), 1.0);
        scene_b.set_viewport(Vec2::new(320.0, 200.0), 1.0);
        scene_a.frame();
        scene_b.frame();

        counter.set(42);
        scene_a.frame();
        scene_b.frame();

        scene_a.pointer_motion(Vec2::new(30.0, 18.0));
        scene_a.pointer_button(MouseButton::Left, true);
        scene_a.pointer_button(MouseButton::Left, false);
        assert_eq!(*cmds_a.borrow(), vec![WindowCommand::Move]);

        let max_b = Vec2::new(320.0 - 12.0 - 24.0 * 2.0 - 6.0 + 12.0, 18.0);
        scene_b.pointer_motion(max_b);
        scene_b.pointer_button(MouseButton::Left, true);
        scene_b.pointer_button(MouseButton::Left, false);
        assert_eq!(*cmds_b.borrow(), vec![WindowCommand::Unmaximize]);
    }
}
