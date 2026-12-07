use std::hint::black_box;
use std::time::Instant;

use acanthus_core::{Color, Signal, Vec2};
use acanthus_scene::{Anchors, Fonts, Layout, Node, Scene};

fn measure(name: &str, budget_us: Option<f64>, iters: usize, mut f: impl FnMut()) {
    for _ in 0..20 {
        f();
    }
    let mut samples_ns = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        f();
        samples_ns.push(start.elapsed().as_nanos() as u64);
    }
    samples_ns.sort_unstable();
    let p50 = samples_ns[samples_ns.len() / 2] as f64 / 1000.0;
    let p95 = samples_ns[(samples_ns.len() * 95) / 100] as f64 / 1000.0;
    let p99 = samples_ns[(samples_ns.len() * 99) / 100] as f64 / 1000.0;
    let tag = match budget_us {
        Some(limit) if p50 <= limit => format!("PASS (budget <= {limit:.0} us)"),
        Some(limit) => format!("OVER (budget <= {limit:.0} us)"),
        None => String::new(),
    };
    println!("{name:<32} p50={p50:8.2} us  p95={p95:8.2} us  p99={p99:8.2} us  {tag}");
}

fn read_proc_kb(path: &str, key: &str) -> Option<u64> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            return rest.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

fn main() {
    let fonts = Fonts::new();
    let mut bar = Scene::new(fonts.clone());
    bar.set_viewport(Vec2::new(1920.0, 36.0), 1.0);
    let root = bar.root();
    let row = bar.add(
        root,
        Node::rect().size(1920.0, 36.0).color(Color::hex(0x1e1e2e)).layout(Layout::row(8.0).padding(8.0, 6.0)),
    );
    let clock = Signal::new("12:00".to_owned());
    for i in 0..22 {
        let chip = bar.add(row, Node::rect().size(72.0, 24.0).radius(6.0).color(Color::hex(0x313244)));
        bar.add(
            chip,
            Node::text(format!("W{i}")).color(Color::hex(0xcdd6f4)).font_size(12.0).anchors(Anchors::center()),
        );
    }
    let clock_chip = bar.add(row, Node::rect().size(84.0, 24.0).radius(6.0).color(Color::hex(0x45475a)));
    bar.add(
        clock_chip,
        Node::text(clock.clone()).color(Color::hex(0xcdd6f4)).font_size(13.0).anchors(Anchors::center()),
    );
    let _ = bar.frame();

    measure("idle_steady_frame", Some(50.0), 500, || {
        let frame = bar.frame();
        black_box(frame.changed);
    });

    let mut tick = 0u32;
    measure("clock_only_bar_frame", Some(300.0), 500, || {
        tick = (tick + 1) % 3600;
        clock.set(format!("{:02}:{:02}", tick / 60, tick % 60));
        let frame = bar.frame();
        black_box(frame.primitives.len());
    });

    let mut big = Scene::new(fonts);
    big.set_viewport(Vec2::new(1280.0, 720.0), 1.0);
    let big_root = big.root();
    let col = big.add(big_root, Node::item().size(1280.0, 720.0).layout(Layout::column(2.0)));
    let pulse = Signal::new(100.0f32);
    for i in 0..500 {
        let item = if i == 0 {
            Node::rect().width(pulse.clone()).height(20.0).radius(4.0).color(Color::hex(0x313244))
        } else {
            Node::rect().size(120.0, 20.0).radius(4.0).color(Color::hex(0x313244))
        };
        big.add(col, item);
    }
    let _ = big.frame();
    let mut toggle = false;
    measure("layout_500_nodes", None, 200, || {
        toggle = !toggle;
        pulse.set(if toggle { 110.0 } else { 100.0 });
        let frame = big.frame();
        black_box(frame.primitives.len());
    });

    let pss_kb = read_proc_kb("/proc/self/smaps_rollup", "Pss:").unwrap_or(0);
    let rss_kb = read_proc_kb("/proc/self/status", "VmRSS:").unwrap_or(0);
    let threads = read_proc_kb("/proc/self/status", "Threads:").unwrap_or(0);
    println!("snapshot: pss={:.1} MB  rss={:.1} MB  threads={threads}", pss_kb as f64 / 1024.0, rss_kb as f64 / 1024.0);
}
