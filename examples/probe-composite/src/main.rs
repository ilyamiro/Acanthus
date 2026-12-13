use std::fs;
use std::rc::Rc;
use std::time::Instant;

use acanthus_anim::Keep;
use acanthus_core::{Color, Signal, Vec2};
use acanthus_image::{Painting, Path};
use acanthus_markup::{Built, Functions, Scope, Value, build, parse};
use acanthus_runtime::Theme;
use acanthus_scene::{Anchors, Fonts, Node, Scene, ShaderData, ShaderEffect, ShaderParams, TransformOrigin};
use acanthus_widgets::chart::{LineChart, line_chart};
use acanthus_widgets::popup_frame::{PopupFrameSpec, popup_frame};
use acanthus_widgets::standard_registry;

pub const MAX_PSS_MB: f64 = 150.0;
pub const MAX_THREADS: u64 = 48;
pub const CLOCK_FRAME_BUDGET_US: f64 = 300.0;
pub const FIRST_FRAME_BUDGET_MS: f64 = 150.0;

struct CompositeScope;

impl Scope for CompositeScope {
    fn roots(&self) -> Vec<String> {
        Vec::new()
    }

    fn get(&self, _: &[String]) -> Option<Value> {
        None
    }
}

const SETTINGS_PANEL_ACN: &str = r#"acn 0
Column {
    id: settings_col
    width: 300
    spacing: 8
    Text {
        text: "Composite settings"
        font_size: 14
        font_weight: 600
    }
    Row {
        spacing: 12
        Text {
            text: "Auto-hide"
            width: 140
        }
        Toggle {
            id: autohide_toggle
            checked: true
        }
    }
    Slider {
        id: opacity_slider
        width: 240
        height: 16
        value: 75
    }
}
"#;

pub struct CompositeShell {
    pub clock_text: Signal<String>,
    pub popup_open: Vec<Signal<bool>>,
    pub spectrum: Signal<Vec<f32>>,
    pub _built_acn: Built,
    pub _keep: Keep,
}

pub fn build_composite_shell(scene: &mut Scene) -> CompositeShell {
    let mut keep = Keep::default();
    let root = scene.root();

    let bar = scene.add(
        root,
        Node::rect()
            .anchors(Anchors { left: Some(0.0), right: Some(0.0), top: Some(0.0), ..Default::default() })
            .height(36.0)
            .color(Color::hex(0x181825)),
    );
    let bar_row = scene.add(
        bar,
        Node::row(12.0).anchors(Anchors { left: Some(12.0), v_center: true, ..Default::default() }).height(24.0),
    );
    for ws in 1..=6 {
        let pill = scene.add(
            bar_row,
            Node::rect().size(24.0, 22.0).radius(6.0).color(if ws == 1 {
                Color::hex(0x89b4fa)
            } else {
                Color::hex(0x313244)
            }),
        );
        scene.add(
            pill,
            Node::text(ws.to_string()).font_size(11.0).color(Color::hex(0xcdd6f4)).anchors(Anchors::center()),
        );
    }
    let clock_text = Signal::new("12:00:00".to_owned());
    scene.add(
        bar,
        Node::text(clock_text.clone())
            .font_size(13.0)
            .font_weight(600)
            .color(Color::hex(0xcdd6f4))
            .anchors(Anchors::center()),
    );
    let tray_row = scene.add(
        bar,
        Node::row(8.0).anchors(Anchors { right: Some(12.0), v_center: true, ..Default::default() }).height(20.0),
    );
    for label in ["NET", "VOL", "BAT 92%", "TRAY"] {
        scene.add(tray_row, Node::text(label).font_size(11.0).color(Color::hex(0xa6adc8)));
    }

    let mut popup_open = Vec::new();
    for i in 0..6 {
        let open = Signal::new(i == 0);
        let holder = scene.add(root, Node::item().x(20.0 + i as f32 * 48.0).y(44.0));
        let card = popup_frame(
            scene,
            holder,
            PopupFrameSpec {
                open: open.clone(),
                width: Signal::constant(220.0),
                height: Signal::constant(140.0),
                radius: Signal::constant(12.0),
                fill: Signal::constant(Color::hex(0x1e1e2e)),
                border: Signal::constant(Color::hex(0x45475a)),
                shadow: Color::hex(0x11111b).with_alpha(0.45),
                shadow_blur: 16.0,
                origin: TransformOrigin::Top,
                slide: 8.0,
            },
        );
        scene.add(card, Node::text(format!("Popup {i}")).font_size(13.0).color(Color::hex(0xcdd6f4)).x(12.0).y(12.0));
        popup_open.push(open);
    }

    let dock = scene.add(
        root,
        Node::rect()
            .width(360.0)
            .height(48.0)
            .radius(14.0)
            .color(Color::hex(0x1e1e2e).with_alpha(0.9))
            .anchors(Anchors { h_center: true, bottom: Some(10.0), ..Default::default() }),
    );
    let dock_row = scene.add(dock, Node::row(8.0).anchors(Anchors::center()).height(36.0));
    for idx in 0..8 {
        scene.add(
            dock_row,
            Node::rect().size(34.0, 34.0).radius(8.0).color(if idx % 2 == 0 {
                Color::hex(0x89b4fa)
            } else {
                Color::hex(0xcba6f7)
            }),
        );
    }

    let widget_card =
        scene.add(root, Node::rect().x(24.0).y(220.0).size(260.0, 140.0).radius(12.0).color(Color::hex(0x1e1e2e)));
    let samples = Signal::new(vec![20.0, 35.0, 48.0, 42.0, 64.0, 58.0, 72.0, 66.0]);
    line_chart(
        scene,
        widget_card,
        LineChart {
            values: samples,
            color: Signal::constant(Color::hex(0x89b4fa)),
            grid_color: Signal::constant(Color::hex(0x45475a)),
            min: Signal::constant(0.0),
            max: Signal::constant(100.0),
            width: 236.0,
            height: 110.0,
            thickness: 2.0,
            fill: 0.25,
            grid: 3,
        },
    );

    let notif_col = scene.add(
        root,
        Node::column(8.0).anchors(Anchors { right: Some(16.0), top: Some(48.0), ..Default::default() }).width(240.0),
    );
    for n in 0..3 {
        let toast = scene.add(
            notif_col,
            Node::rect().size(240.0, 54.0).radius(10.0).color(Color::hex(0x1e1e2e)).border(1.0, Color::hex(0x45475a)),
        );
        scene.add(
            toast,
            Node::text(format!("Notification #{n}")).font_size(12.0).color(Color::hex(0xcdd6f4)).x(10.0).y(10.0),
        );
    }

    let spectrum = Signal::new((0..24).map(|i| 0.25 + (i as f32 * 0.3).sin().abs() * 0.6).collect::<Vec<f32>>());
    let shader_data = {
        let s = spectrum.clone();
        keep.derive(move || ShaderData::from_floats(&s.get()))
    };
    let vis_card =
        scene.add(root, Node::rect().x(310.0).y(220.0).size(300.0, 140.0).radius(12.0).color(Color::hex(0x1e1e2e)));
    scene.add(
        vis_card,
        Node::shader(
            ShaderEffect::VisualizerBars,
            ShaderParams::visualizer_bars(
                Color::hex(0x94e2d5),
                24,
                false,
                0.0,
                2.0,
                [4.0, 96.0],
                0.4,
                [0.4, 1.0],
                true,
                [0.0, 0.0],
                0.0,
            ),
        )
        .shader_data(&shader_data)
        .anchors(Anchors::fill(10.0)),
    );
    scene.add(
        vis_card,
        Node::canvas(|p: &mut Painting| {
            let path =
                Path::new().move_to(Vec2::new(8.0, p.size.y * 0.5)).line_to(Vec2::new(p.size.x - 8.0, p.size.y * 0.5));
            p.stroke(&path, Color::hex(0xcba6f7), 1.5);
        })
        .anchors(Anchors::fill(10.0)),
    );

    let settings_holder = scene.add(root, Node::item().x(640.0).y(220.0));
    let theme = Theme::new();
    let tokens = theme.tokens;
    let registry =
        standard_registry().with_colors(move |role| theme.role(role)).with_scales(move |scale| tokens.scale(scale));
    let doc = parse(SETTINGS_PANEL_ACN).expect("composite settings markup should parse");
    let built_acn =
        build(&doc, &registry, Rc::new(Functions::standard()), Rc::new(CompositeScope), scene, settings_holder)
            .expect("composite settings markup should compile");

    CompositeShell { clock_text, popup_open, spectrum, _built_acn: built_acn, _keep: keep }
}

pub struct MemoryUsage {
    pub pss_mb: f64,
    pub rss_mb: f64,
    pub threads: u64,
    pub vram_mb: Option<f64>,
}

fn parse_kb(text: &str, prefix: &str) -> u64 {
    text.lines().find_map(|l| l.strip_prefix(prefix)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0)
}

fn read_vram_mb() -> Option<f64> {
    let entries = fs::read_dir("/sys/class/drm").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let path = entry.path().join("device/mem_info_vram_used");
        if let Ok(raw) = fs::read_to_string(path)
            && let Ok(bytes) = raw.trim().parse::<u64>()
        {
            return Some(bytes as f64 / (1024.0 * 1024.0));
        }
    }
    None
}

pub fn read_process_memory() -> MemoryUsage {
    let smaps = fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    MemoryUsage {
        pss_mb: parse_kb(&smaps, "Pss:") as f64 / 1024.0,
        rss_mb: parse_kb(&status, "VmRSS:") as f64 / 1024.0,
        threads: parse_kb(&status, "Threads:").max(1),
        vram_mb: read_vram_mb(),
    }
}

pub struct DriftMetrics {
    pub iterations: u32,
    pub start_pss_mb: f64,
    pub end_pss_mb: f64,
    pub start_rss_mb: f64,
    pub end_rss_mb: f64,
    pub elapsed_ms: f64,
    pub gpu_vram_delta_mb: Option<f64>,
}

pub fn measure_day_of_use_drift(fonts: Fonts, iterations: u32) -> DriftMetrics {
    let mut scene = Scene::new(fonts);
    scene.set_viewport(Vec2::new(1280.0, 720.0), 1.0);
    let shell = build_composite_shell(&mut scene);
    scene.frame();
    let warmup = read_process_memory();
    let t0 = Instant::now();
    for i in 0..iterations {
        let sec = i % 60;
        let min = (i / 60) % 60;
        let hr = (i / 3600) % 24;
        shell.clock_text.set(format!("{hr:02}:{min:02}:{sec:02}"));
        if i % 25 == 0 {
            let active = ((i / 25) as usize) % shell.popup_open.len();
            for (idx, open) in shell.popup_open.iter().enumerate() {
                open.set(idx == active);
            }
        }
        if i % 10 == 0 {
            let phase = (i as f32) * 0.1;
            shell.spectrum.set((0..24).map(|b| 0.25 + 0.6 * ((phase + b as f32 * 0.3).sin().abs())).collect());
        }
        acanthus_anim::tick(0.016);
        scene.frame();
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let end = read_process_memory();
    let vram_before = read_vram_mb();
    let gpu_vram_delta_mb = match acanthus_app::testing::Headless::new(960, 540, 1.0) {
        Ok(headless) => {
            let _ = headless.run(&mut scene, &acanthus_app::testing::Script::new(), 16);
            match (vram_before, read_vram_mb()) {
                (Some(a), Some(b)) => Some((b - a).max(0.0)),
                _ => None,
            }
        }
        Err(_) => None,
    };
    DriftMetrics {
        iterations,
        start_pss_mb: warmup.pss_mb,
        end_pss_mb: end.pss_mb,
        start_rss_mb: warmup.rss_mb,
        end_rss_mb: end.rss_mb,
        elapsed_ms,
        gpu_vram_delta_mb,
    }
}

pub struct CompositeMetrics {
    pub first_frame_ms: f64,
    pub clock_frame_p50_us: f64,
    pub idle_frame_p50_us: f64,
    pub primitives: usize,
    pub memory: MemoryUsage,
}

pub fn measure_composite(fonts: Fonts) -> CompositeMetrics {
    let mut scene = Scene::new(fonts);
    scene.set_viewport(Vec2::new(1280.0, 720.0), 1.0);
    let t0 = Instant::now();
    let shell = build_composite_shell(&mut scene);
    let first_frame = scene.frame();
    let first_frame_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let primitives = first_frame.primitives.len();

    let mut clock_samples = Vec::with_capacity(64);
    for i in 0..64u32 {
        shell.clock_text.set(format!("12:00:{:02}", i % 60));
        let start = Instant::now();
        scene.frame();
        clock_samples.push(start.elapsed().as_secs_f64() * 1_000_000.0);
    }
    clock_samples.sort_by(|a, b| a.total_cmp(b));

    let mut idle_samples = Vec::with_capacity(64);
    for _ in 0..64 {
        let start = Instant::now();
        scene.frame();
        idle_samples.push(start.elapsed().as_secs_f64() * 1_000_000.0);
    }
    idle_samples.sort_by(|a, b| a.total_cmp(b));

    let memory = read_process_memory();
    CompositeMetrics {
        first_frame_ms,
        clock_frame_p50_us: clock_samples[clock_samples.len() / 2],
        idle_frame_p50_us: idle_samples[idle_samples.len() / 2],
        primitives,
        memory,
    }
}

fn main() {
    let drift_iters = std::env::args().skip_while(|a| a != "--drift").nth(1).and_then(|s| s.parse::<u32>().ok());
    let fonts = Fonts::new();
    let m = measure_composite(fonts.clone());
    println!("# Acanthus composite performance acceptance (E8.11)");
    println!("- First frame (warm fonts): {:.2} ms (budget <= {:.0} ms)", m.first_frame_ms, FIRST_FRAME_BUDGET_MS);
    println!("- Clock-only bar frame p50: {:.2} us (budget <= {:.0} us)", m.clock_frame_p50_us, CLOCK_FRAME_BUDGET_US);
    println!("- Idle steady frame p50: {:.2} us (budget 0% CPU)", m.idle_frame_p50_us);
    println!("- Primitives: {}", m.primitives);
    println!(
        "- Memory: PSS {:.2} MB (budget <= {:.0} MB), RSS {:.2} MB, threads {} (QML baseline 497 MB RSS, 49 threads)",
        m.memory.pss_mb, MAX_PSS_MB, m.memory.rss_mb, m.memory.threads
    );
    if let Some(iters) = drift_iters {
        let d = measure_day_of_use_drift(fonts, iters);
        println!(
            "- Day-of-use drift ({} frames in {:.1} ms): PSS {:.2} -> {:.2} MB ({:+.2} MB), RSS {:.2} -> {:.2} MB ({:+.2} MB)",
            d.iterations,
            d.elapsed_ms,
            d.start_pss_mb,
            d.end_pss_mb,
            d.end_pss_mb - d.start_pss_mb,
            d.start_rss_mb,
            d.end_rss_mb,
            d.end_rss_mb - d.start_rss_mb,
        );
        if let Some(vram) = d.gpu_vram_delta_mb {
            println!("- Headless GPU VRAM delta (960x540 composite): {:.2} MB", vram);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use acanthus_anim::Easing;
    use acanthus_app::testing::{Headless, Script};
    use acanthus_scene::{AnimatorProp, RenderTrack, RenderTrackThread};

    use super::*;

    #[test]
    fn composite_memory_threads_and_frame_budgets_pass_section_8() {
        let fonts = Fonts::new();
        let m = measure_composite(fonts);
        assert!(m.primitives > 20, "composite shell should emit scene primitives, got {}", m.primitives);
        assert!(
            m.memory.pss_mb <= MAX_PSS_MB,
            "composite PSS {:.2} MB exceeded {MAX_PSS_MB} MB budget",
            m.memory.pss_mb
        );
        assert!(
            m.memory.threads <= MAX_THREADS,
            "composite thread count {} exceeded {MAX_THREADS} budget",
            m.memory.threads
        );
        let first_limit = if cfg!(debug_assertions) { FIRST_FRAME_BUDGET_MS * 4.0 } else { FIRST_FRAME_BUDGET_MS };
        assert!(
            m.first_frame_ms <= first_limit,
            "first frame {:.2} ms exceeded {first_limit:.0} ms limit",
            m.first_frame_ms
        );
        let clock_limit = if cfg!(debug_assertions) { 3000.0 } else { CLOCK_FRAME_BUDGET_US };
        assert!(
            m.clock_frame_p50_us <= clock_limit,
            "clock-only bar frame {:.2} us exceeded {clock_limit:.0} us limit",
            m.clock_frame_p50_us
        );
        assert!(m.idle_frame_p50_us < 100.0, "idle steady frame {:.2} us should be near zero", m.idle_frame_p50_us);
    }

    #[test]
    fn composite_render_track_keeps_refresh_rate_during_600ms_ui_stall() {
        let thread = RenderTrackThread::spawn(Duration::from_millis(16));
        let op_id = thread.next_id();
        let x_id = thread.next_id();
        thread.submit(RenderTrack::tween(op_id, AnimatorProp::Opacity, 0.0, 1.0, 750, Easing::Linear));
        thread.submit(RenderTrack::tween(x_id, AnimatorProp::X, 0.0, 240.0, 750, Easing::OutCubic));

        std::thread::sleep(Duration::from_millis(600));
        let frames_during_stall = thread.frame_log();
        assert!(
            frames_during_stall.len() >= 20,
            "expected smooth render-thread frames during 600 ms UI stall, got {}",
            frames_during_stall.len()
        );

        std::thread::sleep(Duration::from_millis(250));
        let _ = thread.drain_samples();
        let wakeups_before = thread.wakeups();
        std::thread::sleep(Duration::from_millis(120));
        let wakeups_after = thread.wakeups();
        assert_eq!(wakeups_before, wakeups_after, "render track thread must park with 0 wakeups when idle");
    }

    #[test]
    fn headless_composite_renders_all_probe_categories() {
        let Ok(headless) = Headless::new(960, 540, 1.0) else { return };
        let mut scene = Scene::new(Fonts::new());
        let _shell = build_composite_shell(&mut scene);
        let run = headless.run(&mut scene, &Script::new(), 60);
        assert!(run.image.painted() > 15_000, "composite scene should paint full UI, got {}", run.image.painted());
    }

    #[test]
    fn composite_long_run_has_bounded_memory_drift() {
        let d = measure_day_of_use_drift(Fonts::new(), 1_000);
        let pss_drift = (d.end_pss_mb - d.start_pss_mb).max(0.0);
        assert!(pss_drift < 5.0, "expected < 5 MB PSS drift over {} frames, got {:.2} MB", d.iterations, pss_drift);
    }
}
