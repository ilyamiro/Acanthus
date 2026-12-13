use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use acanthus_core::Color;
use acanthus_render::{ThreadedRenderer, wgpu};
use acanthus_scene::{FrameRecord, Primitive, RenderTrack, TrackId, TrackSample, apply_track_override};

enum Target {
    Wayland { surface: wgpu::Surface<'static>, config: wgpu::SurfaceConfiguration },
    Offscreen { view: wgpu::TextureView },
}

struct PendingFrame {
    primitives: Vec<Primitive>,
    size: (u32, u32),
    clear: Color,
}

struct TrackEntry {
    range: Range<usize>,
    track: RenderTrack,
}

struct SurfaceSlot {
    target: Target,
    renderer: ThreadedRenderer,
    base_primitives: Vec<Primitive>,
    size: (u32, u32),
    clear: Color,
    pending: Option<PendingFrame>,
    tracks: Vec<TrackEntry>,
    lost: bool,
}

struct Shared {
    surfaces: HashMap<u64, SurfaceSlot>,
    samples: Vec<TrackSample>,
    frames: Vec<FrameRecord>,
    lost: Vec<u64>,
    shutdown: bool,
}

impl Shared {
    fn has_pending(&self) -> bool {
        self.surfaces.values().any(|s| s.pending.is_some())
    }

    fn has_tracks(&self) -> bool {
        self.surfaces.values().any(|s| !s.tracks.is_empty())
    }

    fn has_work(&self) -> bool {
        self.has_pending() || self.has_tracks()
    }
}

/// Dedicated GPU render thread owning wgpu command submission, Wayland swapchain presentation, and independent render-only animation tracks.
pub struct RenderThread {
    next_id: AtomicU64,
    wakeups: Arc<AtomicU64>,
    submitted: Arc<AtomicU64>,
    state: Arc<(Mutex<Shared>, Condvar)>,
    join: Option<JoinHandle<()>>,
}

impl RenderThread {
    /// Spawns a render thread submitting on `device` and `queue`, pacing active tracks at `frame_interval` and parking with zero wakeups while idle.
    pub fn spawn(device: wgpu::Device, queue: wgpu::Queue, frame_interval: Duration) -> Self {
        let state = Arc::new((
            Mutex::new(Shared {
                surfaces: HashMap::new(),
                samples: Vec::new(),
                frames: Vec::new(),
                lost: Vec::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let wakeups = Arc::new(AtomicU64::new(0));
        let submitted = Arc::new(AtomicU64::new(0));
        let worker_state = state.clone();
        let worker_wakeups = wakeups.clone();
        let worker_submitted = submitted.clone();
        let join = thread::Builder::new()
            .name("acanthus-render".into())
            .spawn(move || {
                run_loop(device, queue, worker_state, worker_wakeups, worker_submitted, frame_interval);
            })
            .expect("spawn render thread");
        RenderThread { next_id: AtomicU64::new(1), wakeups, submitted, state, join: Some(join) }
    }

    pub(crate) fn attach_wayland(
        &self,
        key: u64,
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
        renderer: ThreadedRenderer,
    ) {
        let size = (config.width, config.height);
        let (lock, _) = &*self.state;
        let mut shared = lock.lock().unwrap();
        shared.surfaces.insert(
            key,
            SurfaceSlot {
                target: Target::Wayland { surface, config },
                renderer,
                base_primitives: Vec::new(),
                size,
                clear: Color::TRANSPARENT,
                pending: None,
                tracks: Vec::new(),
                lost: false,
            },
        );
    }

    pub(crate) fn reconfigure_wayland(
        &self,
        key: u64,
        device: &wgpu::Device,
        config: wgpu::SurfaceConfiguration,
        renderer: Option<ThreadedRenderer>,
    ) {
        let (lock, _) = &*self.state;
        let mut shared = lock.lock().unwrap();
        if let Some(slot) = shared.surfaces.get_mut(&key) {
            slot.size = (config.width, config.height);
            if let Target::Wayland { surface, config: current } = &mut slot.target {
                surface.configure(device, &config);
                *current = config;
            }
            if let Some(r) = renderer {
                slot.renderer = r;
            }
            slot.lost = false;
        }
    }

    /// Attaches an offscreen texture view target under `key` for headless GPU submission and verification.
    pub fn attach_offscreen(&self, key: u64, view: wgpu::TextureView, size: (u32, u32), renderer: ThreadedRenderer) {
        let (lock, _) = &*self.state;
        let mut shared = lock.lock().unwrap();
        shared.surfaces.insert(
            key,
            SurfaceSlot {
                target: Target::Offscreen { view },
                renderer,
                base_primitives: Vec::new(),
                size,
                clear: Color::TRANSPARENT,
                pending: None,
                tracks: Vec::new(),
                lost: false,
            },
        );
    }

    /// Removes and drops the render target registered under `key` synchronously before the caller destroys the underlying surface.
    pub fn detach(&self, key: u64) {
        let (lock, _) = &*self.state;
        let mut shared = lock.lock().unwrap();
        shared.surfaces.remove(&key);
        shared.lost.retain(|&id| id != key);
    }

    /// Hands a prepared display list to the render thread for presentation, replacing any earlier unpresented frame for `key`.
    pub fn submit_frame(&self, key: u64, primitives: Vec<Primitive>, size: (u32, u32), clear: Color) {
        let (lock, cv) = &*self.state;
        let mut shared = lock.lock().unwrap();
        if let Some(slot) = shared.surfaces.get_mut(&key) {
            slot.pending = Some(PendingFrame { primitives, size, clear });
            cv.notify_one();
        }
    }

    /// Allocates a fresh [`TrackId`].
    pub fn next_track_id(&self) -> TrackId {
        TrackId::new(self.next_id.fetch_add(1, Ordering::Relaxed))
    }

    /// Registers a render-only animation track on `key` over `range` of primitives and wakes the render thread.
    pub fn submit_track(&self, key: u64, range: Range<usize>, track: RenderTrack) -> TrackId {
        let id = track.id;
        let (lock, cv) = &*self.state;
        let mut shared = lock.lock().unwrap();
        if let Some(slot) = shared.surfaces.get_mut(&key) {
            slot.tracks.retain(|t| t.track.id != id);
            slot.tracks.push(TrackEntry { range, track });
            cv.notify_one();
        }
        id
    }

    /// Cancels an active render track on `key`.
    pub fn cancel_track(&self, key: u64, id: TrackId) {
        let (lock, _) = &*self.state;
        let mut shared = lock.lock().unwrap();
        if let Some(slot) = shared.surfaces.get_mut(&key) {
            slot.tracks.retain(|t| t.track.id != id);
        }
    }

    /// Drains the latest batch of sampled track values to mirror back to UI signals.
    pub fn drain_samples(&self) -> Vec<TrackSample> {
        let (lock, _) = &*self.state;
        std::mem::take(&mut lock.lock().unwrap().samples)
    }

    /// Drains surface keys whose swapchain reported `Lost` and must be recreated on the UI thread.
    pub fn drain_lost(&self) -> Vec<u64> {
        let (lock, _) = &*self.state;
        std::mem::take(&mut lock.lock().unwrap().lost)
    }

    /// Returns a snapshot of frames logged while render tracks were active.
    pub fn frame_log(&self) -> Vec<FrameRecord> {
        let (lock, _) = &*self.state;
        lock.lock().unwrap().frames.clone()
    }

    /// Total number of GPU frames submitted by the render thread.
    pub fn submitted_frames(&self) -> u64 {
        self.submitted.load(Ordering::Acquire)
    }

    /// Total number of active-loop wakeups performed by the render thread.
    pub fn wakeups(&self) -> u64 {
        self.wakeups.load(Ordering::Acquire)
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        let (lock, cv) = &*self.state;
        if let Ok(mut shared) = lock.lock() {
            shared.shutdown = true;
            shared.surfaces.clear();
            cv.notify_all();
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

fn run_loop(
    device: wgpu::Device,
    queue: wgpu::Queue,
    state: Arc<(Mutex<Shared>, Condvar)>,
    wakeups: Arc<AtomicU64>,
    submitted: Arc<AtomicU64>,
    interval: Duration,
) {
    let origin = Instant::now();
    let (lock, cv) = &*state;
    let mut shared = lock.lock().unwrap();
    let mut last_tick: Option<Instant> = None;
    let mut scratch: Vec<Primitive> = Vec::new();
    loop {
        while !shared.has_work() && !shared.shutdown {
            last_tick = None;
            shared = cv.wait(shared).unwrap();
        }
        if shared.shutdown {
            break;
        }
        let now = Instant::now();
        let dt = last_tick.map_or(interval.as_secs_f32(), |prev| now.duration_since(prev).as_secs_f32().min(0.1));
        last_tick = Some(now);
        wakeups.fetch_add(1, Ordering::Release);

        let mut frame_samples = Vec::new();
        let mut newly_lost = Vec::new();
        let mut did_tracks = false;

        for (&key, slot) in &mut shared.surfaces {
            if slot.lost {
                slot.pending = None;
                continue;
            }
            let mut needs_draw = false;
            if let Some(frame) = slot.pending.take() {
                slot.base_primitives = frame.primitives;
                slot.size = frame.size;
                slot.clear = frame.clear;
                needs_draw = true;
            }
            let mut overrides: Vec<(Range<usize>, acanthus_scene::AnimatorProp, f32)> = Vec::new();
            if !slot.tracks.is_empty() {
                did_tracks = true;
                needs_draw = true;
                for entry in &mut slot.tracks {
                    let value = entry.track.advance(dt);
                    frame_samples.push(TrackSample {
                        id: entry.track.id,
                        prop: entry.track.prop,
                        value,
                        finished: entry.track.finished,
                    });
                    overrides.push((entry.range.clone(), entry.track.prop, value));
                }
                slot.tracks.retain(|e| !e.track.finished);
            }
            if !needs_draw {
                continue;
            }
            scratch.clear();
            scratch.extend_from_slice(&slot.base_primitives);
            for (range, prop, value) in overrides {
                apply_track_override(&mut scratch, range, prop, value);
            }
            match &mut slot.target {
                Target::Wayland { surface, config } => match surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(tex) | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                        let view = tex.texture.create_view(&wgpu::TextureViewDescriptor::default());
                        slot.renderer.render_prepared(
                            &device,
                            &queue,
                            &view,
                            (config.width, config.height),
                            &scratch,
                            slot.clear,
                        );
                        queue.present(tex);
                        submitted.fetch_add(1, Ordering::Release);
                    }
                    wgpu::CurrentSurfaceTexture::Outdated => {
                        tracing::debug!("surface outdated on render thread; reconfiguring");
                        surface.configure(&device, config);
                    }
                    wgpu::CurrentSurfaceTexture::Lost => {
                        tracing::debug!("surface lost on render thread; flagging recreate");
                        slot.lost = true;
                        newly_lost.push(key);
                    }
                    other => {
                        tracing::warn!(status = ?std::mem::discriminant(&other), "could not acquire surface texture");
                    }
                },
                Target::Offscreen { view } => {
                    slot.renderer.render_prepared(&device, &queue, view, slot.size, &scratch, slot.clear);
                    submitted.fetch_add(1, Ordering::Release);
                }
            }
        }

        if !newly_lost.is_empty() {
            shared.lost.extend(newly_lost);
        }
        if did_tracks {
            shared.samples.extend_from_slice(&frame_samples);
            shared.frames.push(FrameRecord {
                timestamp_ms: now.duration_since(origin).as_secs_f64() * 1000.0,
                samples: frame_samples,
            });
            if shared.frames.len() > 2048 {
                let excess = shared.frames.len() - 2048;
                shared.frames.drain(..excess);
            }
        }
        if shared.has_tracks() && !shared.has_pending() && !shared.shutdown {
            let remaining = interval.saturating_sub(now.elapsed());
            if !remaining.is_zero() {
                let (next, _) = cv.wait_timeout(shared, remaining).unwrap();
                shared = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acanthus_anim::Easing;
    use acanthus_core::Vec2;
    use acanthus_render::Gpu;
    use acanthus_scene::{AnimatorProp, Fonts, Node, Scene};

    #[test]
    fn render_thread_submits_gpu_frames_during_600ms_ui_stall_and_parks_idle() {
        let instance = Gpu::instance();
        let Ok(gpu) = pollster::block_on(Gpu::new(instance, None)) else { return };
        let fonts = Fonts::new();
        let mut scene = Scene::new(fonts.clone());
        scene.set_viewport(Vec2::new(64.0, 64.0), 1.0);
        let root = scene.root();
        scene.add(root, Node::rect().size(32.0, 32.0).color(Color::WHITE));
        let frame = scene.frame();
        let primitives = frame.primitives.to_vec();
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let ctx = gpu.context(format, scene.images());
        ctx.prepare_assets(&gpu.device, &gpu.queue, &fonts, &primitives);

        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render thread test target"),
            size: wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let renderer = ctx.threaded_renderer(&gpu.device);
        let thread = RenderThread::spawn(gpu.device.clone(), gpu.queue.clone(), Duration::from_millis(16));
        thread.attach_offscreen(1, view, (64, 64), renderer);
        thread.submit_frame(1, primitives.clone(), (64, 64), Color::TRANSPARENT);

        let op_id = TrackId::new(1);
        let x_id = TrackId::new(2);
        thread.submit_track(
            1,
            0..primitives.len(),
            RenderTrack::tween(op_id, AnimatorProp::Opacity, 1.0, 0.2, 480, Easing::Linear),
        );
        thread.submit_track(
            1,
            0..primitives.len(),
            RenderTrack::tween(x_id, AnimatorProp::X, 0.0, 80.0, 480, Easing::OutCubic),
        );

        thread::sleep(Duration::from_millis(600));

        let submitted = thread.submitted_frames();
        let log = thread.frame_log();
        let samples = thread.drain_samples();
        assert!(submitted >= 20, "expected >= 20 GPU submissions during 600ms UI stall, got {submitted}");
        assert!(log.len() >= 20, "expected >= 20 logged render-thread frames, got {}", log.len());
        assert!(samples.iter().any(|s| s.id == op_id && s.finished && (s.value - 0.2).abs() < 1e-3));
        assert!(samples.iter().any(|s| s.id == x_id && s.finished && (s.value - 80.0).abs() < 1e-3));

        thread::sleep(Duration::from_millis(20));
        let wakeups_idle = thread.wakeups();
        thread::sleep(Duration::from_millis(80));
        assert_eq!(thread.wakeups(), wakeups_idle, "render thread must park with 0 wakeups when idle");
    }
}
