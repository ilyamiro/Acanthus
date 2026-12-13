use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use acanthus_anim::{Easing, SpringParams};
use acanthus_core::{Affine2, Vec2};

use crate::animate::Prop;
use crate::display::Primitive;

const SPRING_STEP: f32 = 0.016;

/// Unique identifier for an active render-thread animation track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrackId(u64);

impl TrackId {
    /// Creates a track identifier from a caller-supplied non-zero integer.
    pub fn new(raw: u64) -> Self {
        TrackId(raw)
    }
}

/// Render-only property that can be driven directly by the render thread without waiting on UI work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnimatorProp {
    /// Horizontal translation (`XAnimator`).
    X,
    /// Vertical translation (`YAnimator`).
    Y,
    /// Uniform scale (`ScaleAnimator`).
    Scale,
    /// Rotation in degrees (`RotationAnimator`).
    Rotation,
    /// Opacity from 0 to 1 (`OpacityAnimator`).
    Opacity,
    /// Shader uniform value (`UniformAnimator`).
    Uniform,
    /// Scroll offset along the primary axis.
    ScrollOffset,
}

impl AnimatorProp {
    /// Converts a node [`Prop`] into an [`AnimatorProp`] when it is animator-eligible.
    pub fn from_prop(prop: Prop) -> Option<Self> {
        match prop {
            Prop::X => Some(AnimatorProp::X),
            Prop::Y => Some(AnimatorProp::Y),
            Prop::Scale => Some(AnimatorProp::Scale),
            Prop::Rotation => Some(AnimatorProp::Rotation),
            Prop::Opacity => Some(AnimatorProp::Opacity),
            _ => None,
        }
    }
}

/// Curve driving a [`RenderTrack`] on the render thread, matching Qt's tween and spring stepping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackCurve {
    /// Timed interpolation with a Qt easing curve.
    Tween {
        /// Starting value.
        from: f32,
        /// Target value.
        to: f32,
        /// Duration in seconds; zero completes immediately.
        duration_s: f32,
        /// Easing curve.
        easing: Easing,
        /// Elapsed seconds so far.
        elapsed_s: f32,
    },
    /// Fixed-16 ms spring physics matching [`acanthus_anim::Spring`].
    Spring {
        /// Current value.
        current: f32,
        /// Target value.
        target: f32,
        /// Current velocity.
        velocity: f32,
        /// Spring constants.
        params: SpringParams,
        /// Accumulated sub-step remainder in seconds.
        pending_s: f32,
    },
}

/// A `Send` animation track advanced on the render thread independently of UI thread stalls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderTrack {
    /// Track identifier.
    pub id: TrackId,
    /// Target property.
    pub prop: AnimatorProp,
    /// Curve state.
    pub curve: TrackCurve,
    /// Most recently sampled value.
    pub current: f32,
    /// True once the track has reached its final value.
    pub finished: bool,
}

impl RenderTrack {
    /// Creates a tween track for `prop` from `from` to `to` over `duration_ms` with `easing`.
    pub fn tween(id: TrackId, prop: AnimatorProp, from: f32, to: f32, duration_ms: u32, easing: Easing) -> Self {
        let duration_s = duration_ms as f32 / 1000.0;
        let finished = duration_s <= 0.0;
        let current = if finished { to } else { from };
        RenderTrack {
            id,
            prop,
            curve: TrackCurve::Tween { from, to, duration_s, easing, elapsed_s: 0.0 },
            current,
            finished,
        }
    }

    /// Creates a spring track for `prop` moving from `from` towards `target`.
    pub fn spring(id: TrackId, prop: AnimatorProp, from: f32, target: f32, params: SpringParams) -> Self {
        RenderTrack {
            id,
            prop,
            curve: TrackCurve::Spring { current: from, target, velocity: 0.0, params, pending_s: 0.0 },
            current: from,
            finished: false,
        }
    }

    /// Advances the track by `dt_s` seconds and returns the sampled value.
    pub fn advance(&mut self, dt_s: f32) -> f32 {
        if self.finished {
            return self.current;
        }
        match &mut self.curve {
            TrackCurve::Tween { from, to, duration_s, easing, elapsed_s } => {
                if *duration_s <= 0.0 {
                    self.current = *to;
                    self.finished = true;
                    return self.current;
                }
                *elapsed_s += dt_s.max(0.0);
                let t = (*elapsed_s / *duration_s).clamp(0.0, 1.0);
                if t >= 1.0 {
                    self.current = *to;
                    self.finished = true;
                } else {
                    let e = easing.apply(t);
                    self.current = *from + (*to - *from) * e;
                }
            }
            TrackCurve::Spring { current, target, velocity, params, pending_s } => {
                *pending_s += dt_s.max(0.0);
                while *pending_s >= SPRING_STEP {
                    *pending_s -= SPRING_STEP;
                    let diff = *target - *current;
                    *velocity += (params.spring * diff - params.damping * *velocity) / params.mass;
                    if params.max_velocity > 0.0 {
                        *velocity = velocity.clamp(-params.max_velocity, params.max_velocity);
                    }
                    *current += *velocity * SPRING_STEP;
                    if velocity.abs() < params.epsilon && (*target - *current).abs() < params.epsilon {
                        *current = *target;
                        *velocity = 0.0;
                        self.current = *target;
                        self.finished = true;
                        return self.current;
                    }
                }
                self.current = *current;
            }
        }
        self.current
    }
}

/// Sampled track value mirrored back to the UI thread in one batch per frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackSample {
    /// Track identifier.
    pub id: TrackId,
    /// Property driven by the track.
    pub prop: AnimatorProp,
    /// Sampled value for this frame.
    pub value: f32,
    /// True on the final frame when the track completed.
    pub finished: bool,
}

/// Frame presentation record captured by [`RenderTrackThread`].
#[derive(Debug, Clone)]
pub struct FrameRecord {
    /// Milliseconds since the track thread started.
    pub timestamp_ms: f64,
    /// Samples produced on this frame.
    pub samples: Vec<TrackSample>,
}

/// Applies an incremental render-thread override (`X`, `Y`, `Scale`, `Rotation`, or `Opacity`) directly onto a display-list slice without rebuilding the scene.
pub fn apply_track_override(primitives: &mut [Primitive], range: Range<usize>, prop: AnimatorProp, value: f32) {
    let end = range.end.min(primitives.len());
    let start = range.start.min(end);
    for prim in &mut primitives[start..end] {
        match prop {
            AnimatorProp::X => apply_transform(prim, Affine2::from_translation(Vec2::new(value, 0.0))),
            AnimatorProp::Y => apply_transform(prim, Affine2::from_translation(Vec2::new(0.0, value))),
            AnimatorProp::Scale => apply_transform(prim, Affine2::from_scale(Vec2::splat(value))),
            AnimatorProp::Rotation => apply_transform(prim, Affine2::from_angle(value.to_radians())),
            AnimatorProp::Opacity => {
                let a = value.clamp(0.0, 1.0);
                match prim {
                    Primitive::Quad(q) => {
                        q.start.a *= a;
                        q.end.a *= a;
                        q.border_color.a *= a;
                    }
                    Primitive::Glyph(g) => g.color.a *= a,
                    Primitive::Image(img) => img.opacity *= a,
                    Primitive::LayerBegin(lb) => lb.opacity *= a,
                    _ => {}
                }
            }
            AnimatorProp::Uniform | AnimatorProp::ScrollOffset => {}
        }
    }
}

fn apply_transform(prim: &mut Primitive, delta: Affine2) {
    match prim {
        Primitive::Quad(q) => q.transform = delta * q.transform,
        Primitive::Glyph(g) => g.transform = delta * g.transform,
        Primitive::Image(img) => img.transform = delta * img.transform,
        Primitive::Shader(sh) => sh.transform = delta * sh.transform,
        _ => {}
    }
}

struct Shared {
    tracks: Vec<RenderTrack>,
    samples: Vec<TrackSample>,
    frames: Vec<FrameRecord>,
    shutdown: bool,
}

/// Dedicated render-side animation thread that advances [`RenderTrack`]s at the output refresh interval and parks with zero CPU when idle.
pub struct RenderTrackThread {
    next_id: AtomicU64,
    wakeups: Arc<AtomicU64>,
    state: Arc<(Mutex<Shared>, Condvar)>,
    join: Option<JoinHandle<()>>,
}

impl RenderTrackThread {
    /// Spawns a render track thread ticking at `frame_interval` whenever tracks are active.
    pub fn spawn(frame_interval: Duration) -> Self {
        let state = Arc::new((
            Mutex::new(Shared { tracks: Vec::new(), samples: Vec::new(), frames: Vec::new(), shutdown: false }),
            Condvar::new(),
        ));
        let wakeups = Arc::new(AtomicU64::new(0));
        let worker_state = state.clone();
        let worker_wakeups = wakeups.clone();
        let join = thread::Builder::new()
            .name("acanthus-render-tracks".into())
            .spawn(move || run_loop(worker_state, worker_wakeups, frame_interval))
            .expect("spawn render track thread");
        RenderTrackThread { next_id: AtomicU64::new(1), wakeups, state, join: Some(join) }
    }

    /// Allocates a fresh [`TrackId`].
    pub fn next_id(&self) -> TrackId {
        TrackId(self.next_id.fetch_add(1, Ordering::Relaxed))
    }

    /// Submits a track to run on the render thread and wakes it immediately.
    pub fn submit(&self, track: RenderTrack) -> TrackId {
        let id = track.id;
        let (lock, cv) = &*self.state;
        let mut shared = lock.lock().unwrap();
        shared.tracks.retain(|t| t.id != id);
        shared.tracks.push(track);
        cv.notify_one();
        id
    }

    /// Cancels an active track.
    pub fn cancel(&self, id: TrackId) {
        let (lock, _) = &*self.state;
        let mut shared = lock.lock().unwrap();
        shared.tracks.retain(|t| t.id != id);
    }

    /// Drains the latest batch of sampled track values to mirror back to UI signals.
    pub fn drain_samples(&self) -> Vec<TrackSample> {
        let (lock, _) = &*self.state;
        let mut shared = lock.lock().unwrap();
        std::mem::take(&mut shared.samples)
    }

    /// Returns a snapshot of presented frames logged by the render thread.
    pub fn frame_log(&self) -> Vec<FrameRecord> {
        let (lock, _) = &*self.state;
        lock.lock().unwrap().frames.clone()
    }

    /// Total number of active-tick wakeups performed by the render thread.
    pub fn wakeups(&self) -> u64 {
        self.wakeups.load(Ordering::Relaxed)
    }
}

impl Drop for RenderTrackThread {
    fn drop(&mut self) {
        let (lock, cv) = &*self.state;
        if let Ok(mut shared) = lock.lock() {
            shared.shutdown = true;
            cv.notify_all();
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

fn run_loop(state: Arc<(Mutex<Shared>, Condvar)>, wakeups: Arc<AtomicU64>, interval: Duration) {
    let origin = Instant::now();
    let (lock, cv) = &*state;
    let mut shared = lock.lock().unwrap();
    let mut last_tick: Option<Instant> = None;
    loop {
        while shared.tracks.is_empty() && !shared.shutdown {
            last_tick = None;
            shared = cv.wait(shared).unwrap();
        }
        if shared.shutdown {
            break;
        }
        let now = Instant::now();
        let dt = last_tick.map_or(interval.as_secs_f32(), |prev| now.duration_since(prev).as_secs_f32().min(0.1));
        last_tick = Some(now);
        wakeups.fetch_add(1, Ordering::Relaxed);

        let mut frame_samples = Vec::with_capacity(shared.tracks.len());
        for track in &mut shared.tracks {
            let value = track.advance(dt);
            frame_samples.push(TrackSample { id: track.id, prop: track.prop, value, finished: track.finished });
        }
        shared.tracks.retain(|t| !t.finished);
        shared.samples.extend_from_slice(&frame_samples);
        shared.frames.push(FrameRecord {
            timestamp_ms: now.duration_since(origin).as_secs_f64() * 1000.0,
            samples: frame_samples,
        });
        if shared.frames.len() > 2048 {
            let excess = shared.frames.len() - 2048;
            shared.frames.drain(..excess);
        }
        if !shared.tracks.is_empty() && !shared.shutdown {
            let (guard, _) = cv.wait_timeout(shared, interval).unwrap();
            shared = guard;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tween_and_spring_tracks_reach_targets() {
        let mut tween = RenderTrack::tween(TrackId(1), AnimatorProp::Opacity, 0.0, 1.0, 200, Easing::Linear);
        assert!((tween.advance(0.1) - 0.5).abs() < 1e-4);
        assert!(!tween.finished);
        assert_eq!(tween.advance(0.15), 1.0);
        assert!(tween.finished);

        let mut spring = RenderTrack::spring(TrackId(2), AnimatorProp::X, 0.0, 100.0, SpringParams::new(3.0, 0.4));
        for _ in 0..400 {
            spring.advance(0.016);
            if spring.finished {
                break;
            }
        }
        assert!(spring.finished);
        assert_eq!(spring.current, 100.0);
    }

    #[test]
    fn render_thread_presents_during_ui_stall_and_parks_when_idle() {
        let runner = RenderTrackThread::spawn(Duration::from_millis(16));
        let x_id = runner.next_id();
        let op_id = runner.next_id();
        runner.submit(RenderTrack::tween(x_id, AnimatorProp::X, 0.0, 200.0, 240, Easing::OutCubic));
        runner.submit(RenderTrack::tween(op_id, AnimatorProp::Opacity, 0.0, 1.0, 240, Easing::Linear));

        thread::sleep(Duration::from_millis(320));

        let frames = runner.frame_log();
        assert!(frames.len() >= 10, "expected >=10 frames during UI stall, got {}", frames.len());
        let samples = runner.drain_samples();
        let last_x = samples.iter().rev().find(|s| s.id == x_id).expect("x sample");
        let last_op = samples.iter().rev().find(|s| s.id == op_id).expect("opacity sample");
        assert!(last_x.finished && (last_x.value - 200.0).abs() < 1e-4);
        assert!(last_op.finished && (last_op.value - 1.0).abs() < 1e-4);

        let wakeups_when_idle = runner.wakeups();
        thread::sleep(Duration::from_millis(80));
        assert_eq!(runner.wakeups(), wakeups_when_idle, "render thread must not wake when idle");
    }
}
