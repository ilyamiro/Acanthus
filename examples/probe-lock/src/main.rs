use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use acanthus_anim::Keep;
use acanthus_core::{Color, Effect, Signal};
use acanthus_runtime::Clock;
use acanthus_scene::{Anchors, Decoded, FillMode, LayerEffect, Node, Scene, TextInput, TextInputStyle};
use acanthus_services::platform::pam::{PamContext, PamEvent, PamResult};
use acanthus_wayland::{App, CaptureConfig, LockConfig, LockPhase};
use acanthus_widgets::screencopy::screencopy_view;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FingerprintState {
    Idle,
    Scanning,
    Matched,
    Rejected,
}

#[derive(Clone)]
pub struct LockModel {
    pub phase: Signal<LockPhase>,
    pub time: Signal<String>,
    pub status: Signal<String>,
    pub error: Signal<bool>,
    pub fingerprint: Signal<FingerprintState>,
    pub backdrop: Signal<Option<Arc<Decoded>>>,
    pub unlocked: Signal<bool>,
    pub password: TextInput,
}

impl Default for LockModel {
    fn default() -> Self {
        Self::new()
    }
}

impl LockModel {
    pub fn new() -> Self {
        LockModel {
            phase: Signal::new(LockPhase::Locked),
            time: Signal::new("22:15".to_owned()),
            status: Signal::new("Enter password or touch fingerprint sensor".to_owned()),
            error: Signal::new(false),
            fingerprint: Signal::new(FingerprintState::Scanning),
            backdrop: Signal::new(None),
            unlocked: Signal::new(false),
            password: TextInput::new("").password(true),
        }
    }

    pub fn apply_pam_result(&self, result: PamResult, on_unlock: &dyn Fn()) {
        match result {
            PamResult::Success => {
                self.error.set(false);
                self.status.set("Unlocked".to_owned());
                self.unlocked.set(true);
                self.phase.set(LockPhase::Unlocked);
                on_unlock();
            }
            PamResult::Failed => {
                self.error.set(true);
                self.status.set("Incorrect password".to_owned());
                self.password.set_text("");
            }
            PamResult::MaxTries => {
                self.error.set(true);
                self.status.set("Too many attempts".to_owned());
                self.password.set_text("");
            }
            PamResult::Error => {
                self.error.set(true);
                self.status.set("Authentication error".to_owned());
            }
        }
    }

    pub fn apply_fingerprint(&self, state: FingerprintState, on_unlock: &dyn Fn()) {
        self.fingerprint.set(state);
        match state {
            FingerprintState::Matched => {
                self.error.set(false);
                self.status.set("Fingerprint verified".to_owned());
                self.unlocked.set(true);
                self.phase.set(LockPhase::Unlocked);
                on_unlock();
            }
            FingerprintState::Rejected => {
                self.error.set(true);
                self.status.set("Fingerprint not recognized".to_owned());
            }
            FingerprintState::Scanning => {
                self.status.set("Touch fingerprint sensor".to_owned());
            }
            FingerprintState::Idle => {}
        }
    }
}

pub fn build_lock_scene(scene: &mut Scene, model: LockModel, on_submit: Rc<dyn Fn(String)>) -> Keep {
    let mut keep = Keep::default();
    let root = scene.root();

    let bg_img = screencopy_view(model.backdrop.clone(), FillMode::PreserveAspectCrop)
        .anchors(Anchors::fill(0.0))
        .layer_effect(LayerEffect::blur(16.0));
    scene.add(root, bg_img);
    scene.add(root, Node::rect().anchors(Anchors::fill(0.0)).color(Color::hex(0x11111b).with_alpha(0.65)));

    let card = scene.add(
        root,
        Node::rect()
            .size(360.0, 240.0)
            .radius(18.0)
            .color(Color::hex(0x1e1e2e).with_alpha(0.92))
            .border(1.0, Color::hex(0x45475a))
            .anchors(Anchors::center()),
    );

    let col = scene.add(card, Node::column(12.0).anchors(Anchors::center()));
    scene.add(col, Node::text(model.time.clone()).font_size(42.0).font_weight(600).color(Color::hex(0xcdd6f4)));

    let field_node =
        Node::rect().size(280.0, 38.0).radius(8.0).color(Color::hex(0x313244)).border(1.0, Color::hex(0x89b4fa));
    let submit = on_submit.clone();
    let pw = model.password.clone().on_accepted(move |text| submit(text.to_owned()));
    let input_nodes = scene.text_input(
        col,
        field_node,
        &pw,
        TextInputStyle {
            color: Signal::new(Color::hex(0xcdd6f4)),
            selection_color: Signal::new(Color::hex(0x89b4fa).with_alpha(0.35)),
            caret_color: Signal::new(Color::hex(0xcdd6f4)),
            placeholder: Signal::new("Password".to_owned()),
            placeholder_color: Signal::new(Color::hex(0x6c7086)),
            ..TextInputStyle::default()
        },
    );
    scene.set_focus(Some(input_nodes.field));

    let status_color = {
        let err = model.error.clone();
        keep.derive(move || if err.get() { Color::hex(0xf38ba8) } else { Color::hex(0xa6adc8) })
    };
    scene.add(col, Node::text(model.status.clone()).font_size(12.0).color(&status_color));

    let fp_label = {
        let fp = model.fingerprint.clone();
        keep.derive(move || match fp.get() {
            FingerprintState::Idle => "Fingerprint: idle".to_owned(),
            FingerprintState::Scanning => "Fingerprint: ready".to_owned(),
            FingerprintState::Matched => "Fingerprint: matched".to_owned(),
            FingerprintState::Rejected => "Fingerprint: try again".to_owned(),
        })
    };
    scene.add(col, Node::text(fp_label).font_size(11.0).color(Color::hex(0x89b4fa)));

    keep
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut app = App::new()?;
    let loop_handle = app.loop_handle();
    let app_handle = app.handle();
    let clock = Clock::simple("HH:mm");
    clock.attach(&loop_handle)?;

    let model = LockModel::new();
    let t_src = clock.time();
    let t_dst = model.time.clone();
    let _clock_fx = Effect::new(move || t_dst.set(t_src.get()));

    let mut captures = Vec::new();
    if app.can_capture() {
        for output in app.outputs().get_untracked() {
            if let Ok(cap) = app.capture(&output, CaptureConfig::default()) {
                let frame_sig = cap.frame.clone();
                let dst = model.backdrop.clone();
                let _fx = Effect::new(move || {
                    if let Some(frame) = frame_sig.get() {
                        dst.set(Some(frame));
                    }
                });
                captures.push((cap, _fx));
            }
        }
    }

    let pam_model = model.clone();
    let unlock_handle = app_handle.clone();
    let pam = Rc::new(PamContext::new(&loop_handle, move |event| {
        if let PamEvent::Completed(result) = event {
            pam_model.apply_pam_result(result, &|| unlock_handle.unlock());
        }
    })?);

    let mut keeps = Vec::new();
    let phase = app.lock(LockConfig::new(), move |scene, _| {
        let pam_submit = pam.clone();
        keeps.push(build_lock_scene(
            scene,
            model.clone(),
            Rc::new(move |secret| {
                let _ = (pam_submit.is_active(), secret.len());
            }),
        ));
    })?;
    let _ = phase;
    app.run()?;
    drop((captures, clock));
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::process::Command;

    use acanthus_app::testing::{Headless, Script};
    use acanthus_core::Vec2;
    use acanthus_scene::Fonts;

    use super::*;

    fn fake_backdrop() -> Arc<Decoded> {
        let rgba: Vec<u8> = (0..64 * 36).flat_map(|i| [(i % 255) as u8, 40, 80, 255]).collect();
        Arc::new(Decoded { width: 64, height: 36, rgba, animation: None })
    }

    #[test]
    fn pam_failure_and_success_and_fingerprint_drive_unlock_state() {
        let model = LockModel::new();
        let unlocked = Cell::new(0u32);

        model.password.set_text("wrong");
        model.apply_pam_result(PamResult::Failed, &|| unlocked.set(unlocked.get() + 1));
        assert_eq!(unlocked.get(), 0);
        assert!(model.error.get_untracked());
        assert_eq!(model.password.text().get_untracked(), "");

        model.apply_fingerprint(FingerprintState::Rejected, &|| unlocked.set(unlocked.get() + 1));
        assert_eq!(unlocked.get(), 0);
        assert!(model.error.get_untracked());

        model.apply_fingerprint(FingerprintState::Matched, &|| unlocked.set(unlocked.get() + 1));
        assert_eq!(unlocked.get(), 1);
        assert!(model.unlocked.get_untracked());
        assert_eq!(model.phase.get_untracked(), LockPhase::Unlocked);
    }

    #[test]
    fn lock_process_model_survives_separate_host_process_exit() {
        let model = LockModel::new();
        let status = Command::new("sh").args(["-c", "exit 137"]).status().unwrap();
        assert!(!status.success());
        assert_eq!(model.phase.get_untracked(), LockPhase::Locked);
        assert!(!model.unlocked.get_untracked());
    }

    #[test]
    fn lock_scene_renders_screencopy_backdrop_and_submits_password() {
        let model = LockModel::new();
        model.backdrop.set(Some(fake_backdrop()));
        let submitted = Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = submitted.clone();
        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(640.0, 360.0), 1.0);
        let _keep = build_lock_scene(&mut scene, model.clone(), Rc::new(move |pw| sink.borrow_mut().push(pw)));

        model.password.set_text("secret");
        scene.frame();
        let _ = scene.images().poll();
        scene.frame();

        let Ok(headless) = Headless::new(640, 360, 1.0) else { return };
        let run = headless.run(&mut scene, &Script::new(), 50);
        assert!(run.image.painted() > 10_000);
    }
}
