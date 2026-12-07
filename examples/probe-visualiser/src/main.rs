use std::cell::Cell;
use std::error::Error;
use std::f32::consts::TAU;

use acanthus_anim::Keep;
use acanthus_core::{Color, Rect, Signal, Vec2};
use acanthus_image::{Painting, Path};
use acanthus_scene::{
    Anchors, CursorShape, Node, NodeId, PointerEvent, PointerPhase, Scene, ShaderData, ShaderEffect, ShaderParams,
};
use acanthus_wayland::{App, WindowConfig};

pub const EQ_BANDS: usize = 10;
pub const EQ_MIN_DB: f32 = -12.0;
pub const EQ_MAX_DB: f32 = 12.0;
pub const EQ_FREQS: [&str; EQ_BANDS] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpectrumMode {
    Bars,
    Wave,
}

pub fn synthesize_spectrum(bins: usize, phase: f32, gains_db: &[f32]) -> Vec<f32> {
    if bins == 0 {
        return Vec::new();
    }
    (0..bins)
        .map(|i| {
            let t = i as f32 / bins.max(1) as f32;
            let raw = 0.45 + 0.35 * (phase + t * TAU * 1.5).sin() + 0.15 * (phase * 1.7 - t * TAU * 3.0).cos();
            let gain_db = sample_eq_curve(gains_db, t);
            let gain = 10.0_f32.powf(gain_db / 24.0);
            (raw * gain).clamp(0.02, 1.0)
        })
        .collect()
}

pub fn sample_eq_curve(gains_db: &[f32], t: f32) -> f32 {
    if gains_db.is_empty() {
        return 0.0;
    }
    if gains_db.len() == 1 {
        return gains_db[0].clamp(EQ_MIN_DB, EQ_MAX_DB);
    }
    let pos = t.clamp(0.0, 1.0) * (gains_db.len() - 1) as f32;
    let idx = (pos.floor() as usize).min(gains_db.len() - 2);
    let frac = pos - idx as f32;
    let p0 = gains_db[idx.saturating_sub(1)];
    let p1 = gains_db[idx];
    let p2 = gains_db[idx + 1];
    let p3 = gains_db[(idx + 2).min(gains_db.len() - 1)];
    let t2 = frac * frac;
    let t3 = t2 * frac;
    let catmull = 0.5
        * ((2.0 * p1)
            + (-p0 + p2) * frac
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
            + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
    catmull.clamp(EQ_MIN_DB, EQ_MAX_DB)
}

pub fn gain_to_y(gain_db: f32, height: f32, pad: f32) -> f32 {
    let usable = (height - pad * 2.0).max(1.0);
    let norm = ((gain_db.clamp(EQ_MIN_DB, EQ_MAX_DB) - EQ_MIN_DB) / (EQ_MAX_DB - EQ_MIN_DB)).clamp(0.0, 1.0);
    pad + (1.0 - norm) * usable
}

pub fn y_to_gain(y: f32, height: f32, pad: f32) -> f32 {
    let usable = (height - pad * 2.0).max(1.0);
    let norm = (1.0 - ((y - pad) / usable)).clamp(0.0, 1.0);
    EQ_MIN_DB + norm * (EQ_MAX_DB - EQ_MIN_DB)
}

pub fn band_x(index: usize, count: usize, width: f32, pad: f32) -> f32 {
    let usable = (width - pad * 2.0).max(1.0);
    if count <= 1 {
        return pad + usable * 0.5;
    }
    pad + (index as f32 / (count - 1) as f32) * usable
}

pub fn nearest_band(x: f32, count: usize, width: f32, pad: f32) -> usize {
    if count <= 1 {
        return 0;
    }
    let usable = (width - pad * 2.0).max(1.0);
    let norm = ((x - pad) / usable).clamp(0.0, 1.0);
    (norm * (count - 1) as f32).round() as usize
}

#[derive(Clone)]
pub struct VisualiserModel {
    pub spectrum: Signal<Vec<f32>>,
    pub gains_db: Signal<Vec<f32>>,
    pub mode: Signal<SpectrumMode>,
    pub selected_band: Signal<Option<usize>>,
}

impl Default for VisualiserModel {
    fn default() -> Self {
        Self::new()
    }
}

impl VisualiserModel {
    pub fn new() -> Self {
        let gains = vec![3.0, 2.0, 0.5, -1.0, -1.5, 0.0, 1.5, 2.5, 3.0, 2.0];
        let spectrum = synthesize_spectrum(32, 0.4, &gains);
        VisualiserModel {
            spectrum: Signal::new(spectrum),
            gains_db: Signal::new(gains),
            mode: Signal::new(SpectrumMode::Bars),
            selected_band: Signal::new(None),
        }
    }

    pub fn set_band_gain(&self, band: usize, gain_db: f32) {
        let mut gains = self.gains_db.get_untracked();
        if let Some(slot) = gains.get_mut(band) {
            *slot = gain_db.clamp(EQ_MIN_DB, EQ_MAX_DB);
            let next_spec = synthesize_spectrum(self.spectrum.get_untracked().len().max(32), 0.4, &gains);
            self.gains_db.set(gains);
            self.spectrum.set(next_spec);
        }
    }

    pub fn reset_flat(&self) {
        let gains = vec![0.0; EQ_BANDS];
        let next_spec = synthesize_spectrum(self.spectrum.get_untracked().len().max(32), 0.4, &gains);
        self.gains_db.set(gains);
        self.spectrum.set(next_spec);
    }

    pub fn toggle_mode(&self) {
        let next = match self.mode.get_untracked() {
            SpectrumMode::Bars => SpectrumMode::Wave,
            SpectrumMode::Wave => SpectrumMode::Bars,
        };
        self.mode.set(next);
    }
}

pub struct BuiltVisualiser {
    pub bars_shader: NodeId,
    pub wave_shader: NodeId,
    pub eq_canvas: NodeId,
    pub _keep: Keep,
}

pub fn build_visualiser(scene: &mut Scene, model: VisualiserModel) -> BuiltVisualiser {
    let mut keep = Keep::default();
    let root = scene.root();

    let bg = scene.add(root, Node::rect().color(Color::hex(0x11111b)).anchors(Anchors::fill(0.0)));
    let col = scene.add(
        bg,
        Node::column(12.0).anchors(Anchors {
            left: Some(16.0),
            right: Some(16.0),
            top: Some(16.0),
            bottom: Some(16.0),
            ..Default::default()
        }),
    );

    scene.add(
        col,
        Node::text("Audio visualiser & 10-band equalizer")
            .height(24.0)
            .font_size(16.0)
            .font_weight(600)
            .color(Color::hex(0xcdd6f4)),
    );

    let spec_card = scene.add(
        col,
        Node::rect()
            .width(520.0)
            .height(140.0)
            .radius(12.0)
            .color(Color::hex(0x1e1e2e))
            .border(1.0, Color::hex(0x313244)),
    );

    let shader_data = {
        let spectrum = model.spectrum.clone();
        keep.derive(move || ShaderData::from_floats(&spectrum.get()))
    };
    let bars_visible = {
        let mode = model.mode.clone();
        keep.derive(move || mode.get() == SpectrumMode::Bars)
    };
    let wave_visible = {
        let mode = model.mode.clone();
        keep.derive(move || mode.get() == SpectrumMode::Wave)
    };
    let bars_params = {
        let spectrum = model.spectrum.clone();
        keep.derive(move || {
            let count = spectrum.get().len().max(1);
            ShaderParams::visualizer_bars(
                Color::hex(0x89b4fa),
                count,
                false,
                0.0,
                3.0,
                [4.0, 116.0],
                0.4,
                [0.35, 1.0],
                true,
                [0.0, 0.0],
                0.0,
            )
        })
    };
    let wave_params = {
        let spectrum = model.spectrum.clone();
        keep.derive(move || {
            let count = spectrum.get().len().max(1);
            ShaderParams::visualizer_wave(Color::hex(0x94e2d5), count, false, 0.0, 116.0)
        })
    };

    let bars_shader = scene.add(
        spec_card,
        Node::shader(ShaderEffect::VisualizerBars, &bars_params)
            .shader_data(&shader_data)
            .visible(&bars_visible)
            .anchors(Anchors::fill(12.0)),
    );
    let wave_shader = scene.add(
        spec_card,
        Node::shader(ShaderEffect::VisualizerWave, &wave_params)
            .shader_data(&shader_data)
            .visible(&wave_visible)
            .anchors(Anchors::fill(12.0)),
    );

    let eq_card = scene.add(
        col,
        Node::rect()
            .width(520.0)
            .height(170.0)
            .radius(12.0)
            .color(Color::hex(0x1e1e2e))
            .border(1.0, Color::hex(0x313244)),
    );

    let pad = 18.0_f32;
    let paint_gains = model.gains_db.clone();
    let paint_sel = model.selected_band.clone();
    let drag_model = model.clone();
    let dragging = Cell::new(false);
    let eq_canvas = scene.add(
        eq_card,
        Node::canvas(move |p: &mut Painting| {
            let gains = paint_gains.get();
            let selected = paint_sel.get();
            let w = p.size.x;
            let h = p.size.y;
            if w <= 2.0 || h <= 2.0 || gains.is_empty() {
                return;
            }
            for step in [-12.0_f32, -6.0, 0.0, 6.0, 12.0] {
                let y = gain_to_y(step, h, pad);
                let line = Path::new().move_to(Vec2::new(pad, y)).line_to(Vec2::new(w - pad, y));
                let col = if step == 0.0 {
                    Color::hex(0x585b70).with_alpha(0.75)
                } else {
                    Color::hex(0x313244).with_alpha(0.6)
                };
                p.stroke(&line, col, 1.0);
            }
            let samples = 64usize;
            let mut curve = Path::new();
            let mut area = Path::new();
            let zero_y = gain_to_y(0.0, h, pad);
            for i in 0..=samples {
                let t = i as f32 / samples as f32;
                let x = pad + t * (w - pad * 2.0);
                let y = gain_to_y(sample_eq_curve(&gains, t), h, pad);
                if i == 0 {
                    curve = curve.move_to(Vec2::new(x, y));
                    area = area.move_to(Vec2::new(x, zero_y)).line_to(Vec2::new(x, y));
                } else {
                    curve = curve.line_to(Vec2::new(x, y));
                    area = area.line_to(Vec2::new(x, y));
                }
            }
            area = area.line_to(Vec2::new(w - pad, zero_y)).close();
            p.fill(&area, Color::hex(0xcba6f7).with_alpha(0.22));
            p.stroke(&curve, Color::hex(0xcba6f7), 2.5);

            for (idx, &db) in gains.iter().enumerate() {
                let cx = band_x(idx, gains.len(), w, pad);
                let cy = gain_to_y(db, h, pad);
                let r = if selected == Some(idx) { 6.5 } else { 5.0 };
                let dot = Path::new().arc(Vec2::new(cx, cy), r, 0.0, TAU, false);
                let fill = if selected == Some(idx) { Color::hex(0xf5c2e7) } else { Color::hex(0x89b4fa) };
                p.fill(&dot, fill);
                p.stroke(
                    &Path::new().rect(Rect::new(cx - 0.5, cy, 1.0, (zero_y - cy).abs())),
                    fill.with_alpha(0.35),
                    1.0,
                );
            }
        })
        .anchors(Anchors::fill(8.0))
        .cursor(CursorShape::Pointer)
        .on_pointer(move |ev: PointerEvent| {
            let w = 504.0;
            let h = 154.0;
            let local_x = ev.position.x;
            let local_y = ev.position.y;
            match ev.phase {
                PointerPhase::Press => {
                    dragging.set(true);
                    let band = nearest_band(local_x, EQ_BANDS, w, pad);
                    drag_model.selected_band.set(Some(band));
                    drag_model.set_band_gain(band, y_to_gain(local_y, h, pad));
                }
                PointerPhase::Drag if dragging.get() => {
                    let band = drag_model.selected_band.get_untracked().unwrap_or(0);
                    drag_model.set_band_gain(band, y_to_gain(local_y, h, pad));
                }
                PointerPhase::Release => {
                    dragging.set(false);
                }
                _ => {}
            }
        }),
    );

    let label_row = scene.add(col, Node::row(0.0).width(520.0).height(18.0));
    for label in EQ_FREQS {
        scene.add(label_row, Node::text(label).width(52.0).font_size(11.0).color(Color::hex(0xa6adc8)));
    }

    BuiltVisualiser { bars_shader, wave_shader, eq_canvas, _keep: keep }
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut app = App::new()?;
    let model = VisualiserModel::new();
    let mut keeps = Vec::new();
    let mut cfg = WindowConfig::new("Acanthus visualiser probe");
    cfg.app_id = "acanthus.probe.visualiser".into();
    cfg.size = (560, 400);
    app.window(cfg, move |scene| {
        keeps.push(build_visualiser(scene, model.clone()));
    })?;
    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use acanthus_app::testing::{Headless, Script};
    use acanthus_scene::{Fonts, MouseButton};

    use super::*;

    #[test]
    fn equalizer_curve_interpolates_smoothly_and_modulates_spectrum() {
        let flat = vec![0.0; EQ_BANDS];
        assert!((sample_eq_curve(&flat, 0.5) - 0.0).abs() < 1e-4);

        let boosted = vec![12.0; EQ_BANDS];
        let flat_spec = synthesize_spectrum(32, 0.5, &flat);
        let boost_spec = synthesize_spectrum(32, 0.5, &boosted);
        assert_eq!(flat_spec.len(), 32);
        let flat_avg: f32 = flat_spec.iter().sum::<f32>() / 32.0;
        let boost_avg: f32 = boost_spec.iter().sum::<f32>() / 32.0;
        assert!(boost_avg > flat_avg, "boosted EQ must raise spectrum average ({boost_avg} vs {flat_avg})");

        let y_mid = gain_to_y(0.0, 154.0, 18.0);
        assert!((y_to_gain(y_mid, 154.0, 18.0) - 0.0).abs() < 1e-3);
        assert_eq!(nearest_band(18.0, EQ_BANDS, 504.0, 18.0), 0);
        assert_eq!(nearest_band(486.0, EQ_BANDS, 504.0, 18.0), EQ_BANDS - 1);
    }

    #[test]
    fn dragging_equalizer_canvas_updates_band_gain_and_mode_toggles() {
        let model = VisualiserModel::new();
        let mut scene = Scene::new(Fonts::new());
        scene.set_viewport(Vec2::new(560.0, 400.0), 1.0);
        let built = build_visualiser(&mut scene, model.clone());
        scene.frame();

        let eq_rect = scene.geometry(built.eq_canvas).unwrap();
        let x0 = eq_rect.x + 18.0;
        let y_top = eq_rect.y + 18.0;
        scene.pointer_motion_at(Vec2::new(x0, y_top), 0.0);
        scene.pointer_button_at(MouseButton::Left, true, 0.0);
        scene.pointer_motion_at(Vec2::new(x0, eq_rect.y + eq_rect.h - 18.0), 0.1);
        scene.pointer_button_at(MouseButton::Left, false, 0.1);
        assert_eq!(model.selected_band.get_untracked(), Some(0));
        assert!(model.gains_db.get_untracked()[0] < -8.0);

        model.toggle_mode();
        scene.frame();
        assert!(!scene.get(built.bars_shader).unwrap().visible.get_untracked());
        assert!(scene.get(built.wave_shader).unwrap().visible.get_untracked());

        model.reset_flat();
        assert!(model.gains_db.get_untracked().iter().all(|g| g.abs() < 1e-5));
    }

    #[test]
    fn headless_visualiser_renders_shader_spectrum_and_canvas_curve() {
        let Ok(headless) = Headless::new(560, 400, 1.0) else { return };
        let model = VisualiserModel::new();
        let mut scene = Scene::new(Fonts::new());
        let _built = build_visualiser(&mut scene, model.clone());
        let bars_run = headless.run(&mut scene, &Script::new(), 50);
        assert!(bars_run.image.painted() > 10_000);

        model.toggle_mode();
        let wave_run = headless.run(&mut scene, &Script::new(), 50);
        assert!(wave_run.image.painted() > 10_000);
    }
}
