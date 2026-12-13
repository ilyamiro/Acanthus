# Acanthus performance baselines

Measured 2026-12-07 on the development host (`nix-shell`, Rust release bench profile for benchmarks, debug profile for size comparison).

## Frame and reactive benchmarks

Run with `cargo bench -p acanthus-core --bench reactive_bench` and `cargo bench -p acanthus-scene --bench scene_bench`:

| Benchmark | p50 | p95 | p99 | Budget | Status |
|---|---:|---:|---:|---:|---|
| `signal_set_unobserved` | 0.04 us | 0.05 us | 0.05 us | — | ok |
| `signal_constant_get` | 0.03 us | 0.04 us | 0.04 us | — | ok |
| `memo_diamond_propagate` | 0.23 us | 0.24 us | 0.28 us | — | ok |
| `fanout_200_effects_batch` | 21.05 us | 26.16 us | 38.05 us | — | ok |
| `idle_steady_frame` | 0.07 us | 0.08 us | 0.08 us | <= 50 us | PASS |
| `clock_only_bar_frame` (24 nodes) | 11.65 us | 23.91 us | 25.26 us | <= 300 us | PASS |
| `layout_500_nodes` | 347.64 us | 419.05 us | 516.06 us | — | ok |

## Memory and binary footprint

Run with `cargo xtask baseline`:

- Scene benchmark process (font database + 524 nodes): **5.9 MB PSS**, **8.2 MB RSS**, **1 thread** (target composite shell <= 150 MB PSS; reference QML shell 497 MB RSS, 49 threads).
- Static debug `hello-bar`: 129.48 MB
- Static debug `acanthus`: 132.90 MB
- Shared debug `libacanthus_dylib.so`: 254.53 MB
- Shared debug `plugin-host-test` (linked dynamically against `libacanthus_dylib.so`): 0.44 MB

## Composite performance acceptance (`probe-composite`, E8.11)

Run with `nix-shell --run "cargo run --release -p probe-composite -- --drift 10000"` (combines top bar, 6 morphing popup frames, 8-icon dock, desktop telemetry chart, 3 notification toasts, shader visualiser + canvas EQ, and `.acn` settings panel — 126 primitives):

| Metric | Measured | Budget (`ENGINE.md` §8) | QML shell reference | Status |
|---|---:|---:|---:|---|
| First frame (warm fonts) | 18.87 ms | <= 150 ms | — | PASS |
| Clock-only bar frame p50 | 32.17 us | <= 300 us | — | PASS |
| Idle steady frame p50 | 0.10 us | 0 % CPU | — | PASS |
| Composite PSS | 6.39 MB | <= 150 MB | — | PASS |
| Composite RSS | 8.93 MB | — | 497 MB | PASS |
| Thread count | 1 | < 49 | 49 | PASS |
| 600 ms UI-stall animation (`RenderThread` / `RenderTrackThread`) | >= 20 GPU frames, 0 idle wakeups | smooth during stall, 0 % idle | — | PASS |
| Headless GPU VRAM delta (960x540 composite) | 0.30 MB | minimal | — | PASS |

## Day-of-use drift & allocator comparison (E7.13)

Measured 2026-12-13 on the development host (`nix-shell`, release `probe-composite`, cycling clock ticks, popup morphs, and 24-band spectrum updates across 10,000 and 20,000 continuous frames, comparing default `glibc` malloc against `LD_PRELOAD` `mimalloc 3.5.3` and `jemalloc 5.4.0`):

| Allocator / run | First frame | Clock p50 | Drift run time | PSS start -> end (delta) | RSS start -> end (delta) | VRAM delta |
|---|---:|---:|---:|---:|---:|---:|
| `glibc` malloc (10k frames) | 20.72 ms | 34.36 us | 427.7 ms | 6.57 -> 6.97 MB (+0.40 MB) | 9.09 -> 9.52 MB (+0.43 MB) | 0.30 MB |
| `glibc` malloc (20k frames) | 18.87 ms | 32.17 us | 932.5 ms | 6.33 -> 6.72 MB (+0.39 MB) | 8.87 -> 9.26 MB (+0.39 MB) | 0.00 MB |
| `jemalloc 5.4.0` (10k frames) | 22.79 ms | 37.39 us | 466.3 ms | 7.37 -> 7.76 MB (+0.39 MB) | 11.21 -> 11.60 MB (+0.39 MB) | 0.30 MB |
| `mimalloc 3.5.3` (10k frames) | 21.93 ms | 37.61 us | 473.4 ms | 17.94 -> 19.95 MB (+2.01 MB) | 20.59 -> 22.59 MB (+2.00 MB) | 0.30 MB |

Findings:
- **Zero unbounded drift**: PSS plateaus after initial warmup (+0.40 MB at 10k frames vs +0.39 MB at 20k frames) and runtime scales linearly (427.7 ms -> 932.5 ms) after reusing boundary `Tracker`s in `acanthus-scene` and compacting dropped `EffectId`s in `acanthus-core`.
- **Default allocator decision**: keep system `glibc` malloc — lowest PSS (6.97 MB vs 7.76 MB `jemalloc` and 19.95 MB `mimalloc`), lowest RSS, and fastest 10k-frame throughput (427.7 ms).
- **Plugin boundary verification (E7.11)**: both debug and release `lto = "thin"` builds of `plugins/` pass `plugin-host-test` (shared `libacanthus_dylib.so`, `Signal`/`Scene`/`wgpu::Texture` value transfer across `.so`, caught unwind quarantine, and `SIGABRT` crash report).
