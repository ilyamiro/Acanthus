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

## Remaining E7.13 measurements

- Long-run (day-of-use) RSS/PSS drift and VRAM measurement on a composite shell.
- Allocator comparison (`glibc` malloc vs `mimalloc` vs `tikv-jemallocator`).
