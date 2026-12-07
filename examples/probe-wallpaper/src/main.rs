use std::collections::HashMap;
use std::error::Error;

use acanthus_anim::{Easing, Keep, Tween, start};
use acanthus_core::{Signal, Vec2};
use acanthus_scene::{Anchors, FfmpegDecoder, FillMode, Node, NodeId, Scene, ShaderEffect, ShaderParams, VideoPlayer};
use acanthus_wayland::{Anchor, App, Layer, LayerConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WallpaperMedia {
    Image(String),
    Video(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransitionKind {
    Fade = 0,
    Radial = 1,
    Wipe = 2,
}

#[derive(Clone)]
pub struct WallpaperController {
    pub per_output: HashMap<String, WallpaperMedia>,
    pub default_media: WallpaperMedia,
    pub transition: TransitionKind,
}

impl WallpaperController {
    pub fn new(default_media: WallpaperMedia) -> Self {
        WallpaperController { per_output: HashMap::new(), default_media, transition: TransitionKind::Radial }
    }

    pub fn set_output(&mut self, output: impl Into<String>, media: WallpaperMedia) {
        self.per_output.insert(output.into(), media);
    }

    pub fn for_output(&self, output: &str) -> &WallpaperMedia {
        self.per_output.get(output).unwrap_or(&self.default_media)
    }
}

pub struct WallpaperView {
    pub from_source: Signal<String>,
    pub to_source: Signal<String>,
    pub progress: Signal<f32>,
    pub blend_node: NodeId,
    pub _keep: Keep,
}

impl WallpaperView {
    pub fn transition_to(&self, next_source: String, duration_ms: u32) {
        self.from_source.set(self.to_source.get_untracked());
        self.to_source.set(next_source);
        self.progress.set(0.0);
        let _ = start(Tween::new(&self.progress, 1.0, duration_ms, Easing::OutCubic));
    }
}

pub fn build_image_wallpaper(scene: &mut Scene, initial: String, transition: TransitionKind) -> WallpaperView {
    let mut keep = Keep::default();
    let root = scene.root();
    let from_source = Signal::new(initial.clone());
    let to_source = Signal::new(initial);
    let progress = Signal::new(1.0f32);

    let from_node = scene.add(
        root,
        Node::image(from_source.clone())
            .fill_mode(FillMode::PreserveAspectCrop)
            .anchors(Anchors::fill(0.0))
            .mask_source(),
    );
    let to_node = scene.add(
        root,
        Node::image(to_source.clone())
            .fill_mode(FillMode::PreserveAspectCrop)
            .anchors(Anchors::fill(0.0))
            .mask_source(),
    );

    let style_id = transition as u8 as f32;
    let params = {
        let p = progress.clone();
        keep.derive(move || {
            ShaderParams::wallpaper_blend(p.get(), style_id, Vec2::new(0.5, 0.5), [0.15, 0.0, 0.0, 0.0])
        })
    };
    let blend_node = scene.add(
        root,
        Node::shader(ShaderEffect::WallpaperBlend, params)
            .shader_sources([Some(from_node), Some(to_node)])
            .anchors(Anchors::fill(0.0)),
    );

    WallpaperView { from_source, to_source, progress, blend_node, _keep: keep }
}

pub fn build_video_wallpaper(scene: &mut Scene, player: VideoPlayer) -> NodeId {
    let root = scene.root();
    let node = scene.video_owned(root, player, FillMode::PreserveAspectCrop);
    if let Some(n) = scene.get_mut(node) {
        n.anchors = Signal::constant(Anchors::fill(0.0));
    }
    node
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let path = std::env::args().nth(1).unwrap_or_default();
    let media = if path.ends_with(".mp4") || path.ends_with(".webm") {
        WallpaperMedia::Video(path)
    } else {
        WallpaperMedia::Image(path)
    };
    let controller = WallpaperController::new(media);

    let mut app = App::new()?;
    let mut views = Vec::new();
    app.per_output(
        |_| {
            LayerConfig::new("probe-wallpaper")
                .layer(Layer::Background)
                .anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT)
                .exclusive_zone(-1)
        },
        move |scene, info| match controller.for_output(&info.name) {
            WallpaperMedia::Image(src) => {
                views.push(build_image_wallpaper(scene, src.clone(), controller.transition));
            }
            WallpaperMedia::Video(src) => {
                if let Ok(decoder) = FfmpegDecoder::open(src) {
                    let player = VideoPlayer::start_worker(Box::new(decoder), true, true, true);
                    let _ = build_video_wallpaper(scene, player);
                }
            }
        },
    );
    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use acanthus_app::testing::{Headless, Script};
    use acanthus_scene::{Decoded, Fonts, VideoDecoder, VideoFrame, register_memory_image};

    use super::*;

    fn solid_mem_image(rgba: [u8; 4]) -> String {
        let bytes: Vec<u8> = std::iter::repeat_n(rgba, 32 * 32).flatten().collect();
        register_memory_image(32, 32, &bytes)
    }

    struct FakeVideo {
        frames: Vec<[u8; 4]>,
        cursor: usize,
    }

    impl VideoDecoder for FakeVideo {
        fn next_frame(&mut self) -> Option<VideoFrame> {
            let color = *self.frames.get(self.cursor)?;
            self.cursor += 1;
            let rgba: Vec<u8> = std::iter::repeat_n(color, 16 * 16).flatten().collect();
            Some(VideoFrame {
                image: Arc::new(Decoded { width: 16, height: 16, rgba, animation: None }),
                pts_ms: self.cursor as u64 * 16,
                duration_ms: 16,
            })
        }

        fn reset(&mut self) -> bool {
            self.cursor = 0;
            true
        }
    }

    #[test]
    fn per_output_controller_assigns_distinct_media_per_monitor() {
        let mut ctrl = WallpaperController::new(WallpaperMedia::Image("default.png".into()));
        ctrl.set_output("eDP-1", WallpaperMedia::Image("laptop.png".into()));
        ctrl.set_output("HDMI-A-1", WallpaperMedia::Video("ambient.mp4".into()));
        assert_eq!(ctrl.for_output("eDP-1"), &WallpaperMedia::Image("laptop.png".into()));
        assert_eq!(ctrl.for_output("HDMI-A-1"), &WallpaperMedia::Video("ambient.mp4".into()));
        assert_eq!(ctrl.for_output("DP-2"), &WallpaperMedia::Image("default.png".into()));
    }

    fn settle_images(scene: &mut Scene) {
        let start = std::time::Instant::now();
        while !scene.images().poll() && start.elapsed() < std::time::Duration::from_secs(2) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn shader_transition_blends_from_old_wallpaper_to_new_wallpaper() {
        let Ok(headless) = Headless::new(64, 64, 1.0) else { return };
        let red = solid_mem_image([220, 40, 40, 255]);
        let blue = solid_mem_image([40, 80, 220, 255]);

        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(64.0, 64.0), 1.0);
        let view = build_image_wallpaper(&mut scene, red, TransitionKind::Fade);
        scene.frame();
        settle_images(&mut scene);
        let before = headless.shot(&mut scene);
        let px_before = before.pixel(32, 32);

        view.transition_to(blue, 200);
        scene.frame();
        settle_images(&mut scene);
        let run = headless.run(&mut scene, &Script::new(), 260);
        let px_after = run.image.pixel(32, 32);
        assert!(run.drawn_frames() >= 3);
        assert!(px_before[0] > px_before[2], "initial frame should be red, got {px_before:?}");
        assert!(px_after[2] > px_after[0], "final frame should be blue, got {px_after:?}");
    }

    #[test]
    fn video_wallpaper_advances_decoded_frames_on_scene() {
        let decoder = FakeVideo { frames: vec![[20, 200, 40, 255], [200, 180, 20, 255]], cursor: 0 };
        let mut player = VideoPlayer::new(Box::new(decoder));
        assert!(player.step(16));
        assert!(player.frame.get_untracked().is_some());
        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(64.0, 64.0), 1.0);
        let node = build_video_wallpaper(&mut scene, player);
        scene.frame();
        assert!(scene.get(node).is_some());
    }
}
