use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use acanthus_core::{Effect, Signal};
use acanthus_image::{Decoded, FillMode, MemorySlot};

use crate::dynamic::Host;
use crate::node::{Node, NodeId};
use crate::scene::Scene;

/// One decoded RGBA8 video frame with presentation timestamp and frame duration.
#[derive(Debug, Clone)]
pub struct VideoFrame {
    /// Straight RGBA8 pixel buffer.
    pub image: Arc<Decoded>,
    /// Presentation timestamp in milliseconds.
    pub pts_ms: u64,
    /// Display duration of this frame in milliseconds.
    pub duration_ms: u32,
}

/// Source of sequential RGBA8 frames for [`VideoPlayer`].
pub trait VideoDecoder: Send {
    /// Produces the next frame, or `None` at end of stream.
    fn next_frame(&mut self) -> Option<VideoFrame>;
    /// Rewinds to the start of the stream for looping; returns true on success.
    fn reset(&mut self) -> bool;
    /// Optional total duration in milliseconds.
    fn duration_ms(&self) -> Option<u64> {
        None
    }
}

/// Minimal FFmpeg pipeline decoding video frames on demand with hardware acceleration (`-hwaccel auto`) where available.
pub struct FfmpegDecoder {
    source: PathBuf,
    width: u32,
    height: u32,
    frame_ms: u32,
    frame_index: u64,
    child: Option<Child>,
    stdout: Option<ChildStdout>,
}

impl FfmpegDecoder {
    /// Probes dimensions and frame rate of `source` with `ffprobe` and opens an `ffmpeg` RGBA8 decode stream.
    pub fn open(source: impl AsRef<Path>) -> Result<Self, String> {
        let source = source.as_ref().to_path_buf();
        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height,r_frame_rate",
                "-of",
                "csv=p=0:s=x",
            ])
            .arg(&source)
            .output()
            .map_err(|e| format!("ffprobe failed: {e}"))?;
        if !probe.status.success() {
            return Err(format!("ffprobe exited with {}", probe.status));
        }
        let info = String::from_utf8_lossy(&probe.stdout);
        let parts: Vec<&str> = info.trim().split('x').collect();
        if parts.len() < 2 {
            return Err(format!("unexpected ffprobe output: `{}`", info.trim()));
        }
        let width: u32 = parts[0].parse().map_err(|_| "invalid video width".to_owned())?;
        let height: u32 = parts[1].parse().map_err(|_| "invalid video height".to_owned())?;
        let fps = parts.get(2).and_then(|s| parse_rate(s)).unwrap_or(30.0).clamp(1.0, 240.0);
        let frame_ms = (1000.0 / fps).round().max(1.0) as u32;
        let mut decoder = FfmpegDecoder { source, width, height, frame_ms, frame_index: 0, child: None, stdout: None };
        decoder.spawn()?;
        Ok(decoder)
    }

    fn spawn(&mut self) -> Result<(), String> {
        self.stop_child();
        let mut child = Command::new("ffmpeg")
            .args(["-v", "error", "-hwaccel", "auto", "-i"])
            .arg(&self.source)
            .args(["-an", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("ffmpeg spawn failed: {e}"))?;
        let stdout = child.stdout.take();
        self.child = Some(child);
        self.stdout = stdout;
        self.frame_index = 0;
        Ok(())
    }

    fn stop_child(&mut self) {
        self.stdout = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for FfmpegDecoder {
    fn drop(&mut self) {
        self.stop_child();
    }
}

impl VideoDecoder for FfmpegDecoder {
    fn next_frame(&mut self) -> Option<VideoFrame> {
        let stdout = self.stdout.as_mut()?;
        let byte_len = (self.width as usize).checked_mul(self.height as usize)?.checked_mul(4)?;
        let mut rgba = vec![0u8; byte_len];
        if stdout.read_exact(&mut rgba).is_err() {
            return None;
        }
        let pts_ms = self.frame_index.saturating_mul(self.frame_ms as u64);
        self.frame_index += 1;
        Some(VideoFrame {
            image: Arc::new(Decoded { width: self.width, height: self.height, rgba, animation: None }),
            pts_ms,
            duration_ms: self.frame_ms,
        })
    }

    fn reset(&mut self) -> bool {
        self.spawn().is_ok()
    }
}

fn parse_rate(raw: &str) -> Option<f32> {
    if let Some((num, den)) = raw.split_once('/') {
        let n: f32 = num.parse().ok()?;
        let d: f32 = den.parse().ok()?;
        if d > 0.0 {
            return Some(n / d);
        }
        return None;
    }
    raw.parse().ok()
}

struct Worker {
    rx: Receiver<VideoFrame>,
    playing: Arc<AtomicBool>,
    looping: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

/// Reactive video playback controller driving a [`Scene::video`] node, supporting deterministic stepping and background worker decode.
pub struct VideoPlayer {
    /// Whether playback is running.
    pub playing: Signal<bool>,
    /// Whether playback rewinds at end of stream.
    pub looping: Signal<bool>,
    /// Whether audio output is muted.
    pub muted: Signal<bool>,
    /// Current presentation timestamp in milliseconds.
    pub position_ms: Signal<u64>,
    /// Latest decoded frame shown by the video node.
    pub frame: Signal<Option<Arc<Decoded>>>,
    decoder: Option<Box<dyn VideoDecoder>>,
    pending_ms: u64,
    current_duration_ms: u64,
    worker: Option<Worker>,
}

impl VideoPlayer {
    /// Creates a video player driven deterministically via [`VideoPlayer::step`].
    pub fn new(decoder: Box<dyn VideoDecoder>) -> Self {
        VideoPlayer {
            playing: Signal::new(true),
            looping: Signal::new(true),
            muted: Signal::new(true),
            position_ms: Signal::new(0),
            frame: Signal::new(None),
            decoder: Some(decoder),
            pending_ms: 0,
            current_duration_ms: 0,
            worker: None,
        }
    }

    /// Creates a video player decoding frames on a background worker thread; call [`VideoPlayer::poll`] on the UI thread to latch new frames.
    pub fn start_worker(mut decoder: Box<dyn VideoDecoder>, playing: bool, looping: bool, muted: bool) -> Self {
        let (tx, rx) = mpsc::sync_channel::<VideoFrame>(2);
        let a_playing = Arc::new(AtomicBool::new(playing));
        let a_looping = Arc::new(AtomicBool::new(looping));
        let stop = Arc::new(AtomicBool::new(false));
        let (w_play, w_loop, w_stop) = (a_playing.clone(), a_looping.clone(), stop.clone());
        let join = thread::Builder::new()
            .name("acanthus-video".into())
            .spawn(move || {
                while !w_stop.load(Ordering::Acquire) {
                    if !w_play.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_millis(16));
                        continue;
                    }
                    match decoder.next_frame() {
                        Some(frame) => {
                            let wait = Duration::from_millis(frame.duration_ms.max(1) as u64);
                            if tx.send(frame).is_err() {
                                break;
                            }
                            thread::sleep(wait);
                        }
                        None => {
                            if w_loop.load(Ordering::Acquire) && decoder.reset() {
                                continue;
                            }
                            w_play.store(false, Ordering::Release);
                        }
                    }
                }
            })
            .expect("spawn video decode thread");
        VideoPlayer {
            playing: Signal::new(playing),
            looping: Signal::new(looping),
            muted: Signal::new(muted),
            position_ms: Signal::new(0),
            frame: Signal::new(None),
            decoder: None,
            pending_ms: 0,
            current_duration_ms: 0,
            worker: Some(Worker { rx, playing: a_playing, looping: a_looping, stop, join: Some(join) }),
        }
    }

    /// Advances a deterministic player by `dt_ms` milliseconds, returning true when a new frame was latched.
    pub fn step(&mut self, dt_ms: u64) -> bool {
        if !self.playing.get_untracked() {
            return false;
        }
        let Some(decoder) = self.decoder.as_mut() else {
            return self.poll();
        };
        let had_frame = self.frame.with_untracked(|f| f.is_some());
        if had_frame {
            self.pending_ms = self.pending_ms.saturating_add(dt_ms);
            if self.pending_ms < self.current_duration_ms {
                return false;
            }
            self.pending_ms = self.pending_ms.saturating_sub(self.current_duration_ms);
        }
        let next = match decoder.next_frame() {
            Some(f) => Some(f),
            None if self.looping.get_untracked() && decoder.reset() => decoder.next_frame(),
            None => {
                self.playing.set(false);
                None
            }
        };
        if let Some(vf) = next {
            self.current_duration_ms = vf.duration_ms.max(1) as u64;
            self.position_ms.set(vf.pts_ms);
            self.frame.set(Some(vf.image));
            true
        } else {
            false
        }
    }

    /// Synchronises worker controls and latches the latest decoded frame from the background worker, returning true if updated.
    pub fn poll(&mut self) -> bool {
        let Some(worker) = &self.worker else {
            return false;
        };
        worker.playing.store(self.playing.get_untracked(), Ordering::Release);
        worker.looping.store(self.looping.get_untracked(), Ordering::Release);
        let mut latest = None;
        while let Ok(frame) = worker.rx.try_recv() {
            latest = Some(frame);
        }
        if let Some(vf) = latest {
            self.position_ms.set(vf.pts_ms);
            self.frame.set(Some(vf.image));
            true
        } else {
            false
        }
    }
}

struct VideoHost {
    node: NodeId,
    player: VideoPlayer,
}

impl Host for VideoHost {
    fn sync(&mut self, scene: &mut Scene) -> bool {
        if !scene.contains(self.node) {
            return false;
        }
        self.player.poll();
        true
    }
}

impl Scene {
    /// Adds an image node displaying the frames of `player` via a single resident [`MemorySlot`].
    pub fn video(&mut self, parent: NodeId, player: &VideoPlayer, fill: FillMode) -> NodeId {
        let slot = Rc::new(MemorySlot::new());
        let source = Signal::new(String::new());
        let frame = player.frame.clone();
        let slot_for_effect = slot.clone();
        let src_for_effect = source.clone();
        let effect = Effect::new(move || {
            let url = frame.with(|f| f.as_ref().map(|img| slot_for_effect.set_shared(img.clone())).unwrap_or_default());
            src_for_effect.set(url);
        });
        self.add(parent, Node::image(source).fill_mode(fill).own(effect).own(slot))
    }

    /// Adds a video node that owns `player` and polls its worker thread automatically on every frame until the node is removed.
    pub fn video_owned(&mut self, parent: NodeId, player: VideoPlayer, fill: FillMode) -> NodeId {
        let node = self.video(parent, &player, fill);
        self.push_host(Box::new(VideoHost { node, player }));
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SyntheticDecoder {
        frames: Vec<VideoFrame>,
        idx: usize,
    }

    impl SyntheticDecoder {
        fn new(count: usize, frame_ms: u32) -> Self {
            let frames = (0..count)
                .map(|i| VideoFrame {
                    image: Arc::new(Decoded {
                        width: 4,
                        height: 4,
                        rgba: vec![(i * 40) as u8; 4 * 4 * 4],
                        animation: None,
                    }),
                    pts_ms: i as u64 * frame_ms as u64,
                    duration_ms: frame_ms,
                })
                .collect();
            SyntheticDecoder { frames, idx: 0 }
        }
    }

    impl VideoDecoder for SyntheticDecoder {
        fn next_frame(&mut self) -> Option<VideoFrame> {
            let f = self.frames.get(self.idx)?.clone();
            self.idx += 1;
            Some(f)
        }

        fn reset(&mut self) -> bool {
            self.idx = 0;
            true
        }
    }

    #[test]
    fn video_player_steps_pauses_and_loops_into_scene_node() {
        let mut player = VideoPlayer::new(Box::new(SyntheticDecoder::new(2, 33)));
        let mut scene = Scene::new(crate::Fonts::new());
        let root = scene.root();
        let node = scene.video(root, &player, FillMode::PreserveAspectCrop);
        scene.frame();

        assert!(player.step(0));
        assert_eq!(player.position_ms.get_untracked(), 0);
        assert!(player.step(33));
        assert_eq!(player.position_ms.get_untracked(), 33);

        player.playing.set(false);
        assert!(!player.step(33));
        assert_eq!(player.position_ms.get_untracked(), 33);

        player.playing.set(true);
        assert!(player.step(33));
        assert_eq!(player.position_ms.get_untracked(), 0);

        player.looping.set(false);
        assert!(player.step(33));
        assert!(!player.step(33));
        assert!(!player.playing.get_untracked());
        assert!(scene.contains(node));
    }

    #[test]
    fn video_worker_decodes_frames_in_background() {
        let mut player = VideoPlayer::start_worker(Box::new(SyntheticDecoder::new(3, 5)), true, true, true);
        let start = std::time::Instant::now();
        while !player.poll() && start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(player.frame.with_untracked(|f| f.is_some()));
    }
}
