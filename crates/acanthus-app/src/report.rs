use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::crash::version_string;

/// One frame timing sample recorded by a running scene.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FrameSample {
    /// Total frame duration in milliseconds.
    pub frame_ms: f32,
    /// Time spent in scene layout in milliseconds.
    pub layout_ms: f32,
    /// Time spent building the display list in milliseconds.
    pub display_ms: f32,
    /// Primitive count emitted for the frame.
    pub primitives: usize,
}

/// Aggregated percentiles and late-frame breakdown over a sequence of [`FrameSample`]s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameSummary {
    /// Number of samples.
    pub count: usize,
    /// Median frame duration in milliseconds.
    pub p50_ms: f32,
    /// 95th-percentile frame duration in milliseconds.
    pub p95_ms: f32,
    /// 99th-percentile frame duration in milliseconds.
    pub p99_ms: f32,
    /// Maximum frame duration in milliseconds.
    pub max_ms: f32,
    /// Count of frames exceeding the target budget.
    pub late_frames: usize,
    /// Average layout time across late frames (or all frames if none are late).
    pub avg_layout_ms: f32,
    /// Average display-list time across late frames (or all frames if none are late).
    pub avg_display_ms: f32,
    /// Average primitive count.
    pub avg_primitives: usize,
}

impl FrameSummary {
    /// Computes percentiles and late-frame breakdown against `budget_ms`.
    pub fn from_samples(samples: &[FrameSample], budget_ms: f32) -> Self {
        if samples.is_empty() {
            return FrameSummary {
                count: 0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
                max_ms: 0.0,
                late_frames: 0,
                avg_layout_ms: 0.0,
                avg_display_ms: 0.0,
                avg_primitives: 0,
            };
        }
        let mut sorted: Vec<f32> = samples.iter().map(|s| s.frame_ms).collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let pct = |p: f32| -> f32 {
            let idx = ((sorted.len() as f32 * p).ceil() as usize).saturating_sub(1).min(sorted.len() - 1);
            sorted[idx]
        };
        let late: Vec<&FrameSample> = samples.iter().filter(|s| s.frame_ms > budget_ms).collect();
        let focus: &[&FrameSample] = if late.is_empty() { &[] } else { &late };
        let (avg_layout_ms, avg_display_ms) = if focus.is_empty() {
            let n = samples.len() as f32;
            (
                samples.iter().map(|s| s.layout_ms).sum::<f32>() / n,
                samples.iter().map(|s| s.display_ms).sum::<f32>() / n,
            )
        } else {
            let n = focus.len() as f32;
            (focus.iter().map(|s| s.layout_ms).sum::<f32>() / n, focus.iter().map(|s| s.display_ms).sum::<f32>() / n)
        };
        let avg_primitives = samples.iter().map(|s| s.primitives).sum::<usize>() / samples.len();
        FrameSummary {
            count: samples.len(),
            p50_ms: pct(0.50),
            p95_ms: pct(0.95),
            p99_ms: pct(0.99),
            max_ms: *sorted.last().unwrap_or(&0.0),
            late_frames: late.len(),
            avg_layout_ms,
            avg_display_ms,
            avg_primitives,
        }
    }
}

/// Sanitised entry describing another busy process (executable name and CPU ticks only, no paths or user info).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessLoad {
    /// Executable comm name (up to 15 bytes from `/proc/<pid>/stat`).
    pub name: String,
    /// Cumulative user + system CPU ticks.
    pub ticks: u64,
}

/// Anonymised host hardware and process metrics included in a performance report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemSnapshot {
    /// Version and distributor string.
    pub version: String,
    /// Graphics adapter name, or `"unknown"`.
    pub adapter: String,
    /// Process resident set size in KiB.
    pub rss_kb: Option<u64>,
    /// Process proportional set size in KiB.
    pub pss_kb: Option<u64>,
    /// Process thread count.
    pub threads: Option<u32>,
    /// Current CPU0 clock in MHz.
    pub cpu_freq_mhz: Option<u32>,
    /// Maximum reported thermal zone temperature in degrees Celsius.
    pub cpu_temp_c: Option<f32>,
    /// Up to five busiest other processes by cumulative CPU ticks.
    pub busiest_processes: Vec<ProcessLoad>,
}

impl SystemSnapshot {
    /// Collects anonymised metrics from `/proc` and `/sys` for the current machine.
    pub fn collect(adapter: Option<&str>) -> Self {
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let rss_kb = parse_status_kb(&status, "VmRSS:");
        let threads = parse_status_u32(&status, "Threads:");
        let smaps = fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
        let pss_kb = parse_status_kb(&smaps, "Pss:");
        let cpu_freq_mhz = fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|khz| (khz / 1000) as u32);
        let cpu_temp_c = read_max_thermal_c(Path::new("/sys/class/thermal"));
        let busiest_processes = read_busiest_processes(std::process::id(), 5);
        SystemSnapshot {
            version: version_string(),
            adapter: adapter.unwrap_or("unknown").to_owned(),
            rss_kb,
            pss_kb,
            threads,
            cpu_freq_mhz,
            cpu_temp_c,
            busiest_processes,
        }
    }
}

/// Complete field performance report formatted as Markdown with no personal data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerfReport {
    /// Observation window duration in seconds.
    pub duration_secs: u64,
    /// Target frame budget in milliseconds (e.g. 16.67 ms for 60 Hz).
    pub budget_ms: f32,
    /// Aggregated frame timing statistics.
    pub frames: FrameSummary,
    /// Anonymised host hardware and process metrics.
    pub system: SystemSnapshot,
}

impl PerfReport {
    /// Renders the report as Markdown suitable for pasting into a bug report.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Acanthus performance report\n");
        let _ = writeln!(out, "- Version: `{}`", self.system.version);
        let _ = writeln!(out, "- Adapter: `{}`", self.system.adapter);
        let _ = writeln!(out, "- Window: {} s (budget {:.2} ms)", self.duration_secs, self.budget_ms);
        if let Some(rss) = self.system.rss_kb {
            let _ = writeln!(out, "- RSS: {:.1} MB", rss as f64 / 1024.0);
        }
        if let Some(pss) = self.system.pss_kb {
            let _ = writeln!(out, "- PSS: {:.1} MB", pss as f64 / 1024.0);
        }
        if let Some(t) = self.system.threads {
            let _ = writeln!(out, "- Threads: {t}");
        }
        if let Some(mhz) = self.system.cpu_freq_mhz {
            let _ = writeln!(out, "- CPU clock: {mhz} MHz");
        }
        if let Some(temp) = self.system.cpu_temp_c {
            let _ = writeln!(out, "- CPU temperature: {temp:.1} C");
        }
        let _ = writeln!(out, "\n## Frame times\n");
        let _ = writeln!(out, "| Metric | Value |");
        let _ = writeln!(out, "|---|---:|");
        let _ = writeln!(out, "| Samples | {} |", self.frames.count);
        let _ = writeln!(out, "| p50 | {:.2} ms |", self.frames.p50_ms);
        let _ = writeln!(out, "| p95 | {:.2} ms |", self.frames.p95_ms);
        let _ = writeln!(out, "| p99 | {:.2} ms |", self.frames.p99_ms);
        let _ = writeln!(out, "| Max | {:.2} ms |", self.frames.max_ms);
        let _ = writeln!(out, "| Late (> {:.2} ms) | {} |", self.budget_ms, self.frames.late_frames);
        let _ = writeln!(out, "| Avg layout (late/all) | {:.2} ms |", self.frames.avg_layout_ms);
        let _ = writeln!(out, "| Avg display list (late/all) | {:.2} ms |", self.frames.avg_display_ms);
        let _ = writeln!(out, "| Avg primitives | {} |", self.frames.avg_primitives);
        if !self.system.busiest_processes.is_empty() {
            let _ = writeln!(out, "\n## Busiest other processes\n");
            for proc in &self.system.busiest_processes {
                let _ = writeln!(out, "- `{}` ({} ticks)", proc.name, proc.ticks);
            }
        }
        out
    }
}

/// Parses a `<key> <num> kB` line from `/proc/self/status` or `/proc/self/smaps_rollup`.
pub fn parse_status_kb(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(key))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|num| num.parse::<u64>().ok())
}

fn parse_status_u32(text: &str, key: &str) -> Option<u32> {
    text.lines()
        .find_map(|line| line.strip_prefix(key))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|num| num.parse::<u32>().ok())
}

/// Parses process comm name and cumulative utime + stime ticks from a `/proc/<pid>/stat` line.
pub fn parse_proc_stat(line: &str) -> Option<ProcessLoad> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close <= open {
        return None;
    }
    let name = line[open + 1..close].to_owned();
    let fields: Vec<&str> = line[close + 1..].split_whitespace().collect();
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(ProcessLoad { name, ticks: utime.saturating_add(stime) })
}

fn read_max_thermal_c(dir: &Path) -> Option<f32> {
    let entries = fs::read_dir(dir).ok()?;
    let mut best: Option<f32> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("thermal_zone") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(entry.path().join("temp"))
            && let Ok(milli) = raw.trim().parse::<i64>()
            && (0..150_000).contains(&milli)
        {
            let c = milli as f32 / 1000.0;
            best = Some(best.map_or(c, |b| b.max(c)));
        }
    }
    best
}

fn read_busiest_processes(self_pid: u32, limit: usize) -> Vec<ProcessLoad> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut loads = Vec::new();
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        if let Ok(stat) = fs::read_to_string(entry.path().join("stat"))
            && let Some(load) = parse_proc_stat(&stat)
            && load.ticks > 0
        {
            loads.push(load);
        }
    }
    loads.sort_by_key(|p| std::cmp::Reverse(p.ticks));
    loads.truncate(limit);
    loads
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_summary_computes_percentiles_and_late_breakdown() {
        let samples: Vec<FrameSample> = (1..=100)
            .map(|i| FrameSample {
                frame_ms: i as f32 * 0.2,
                layout_ms: if i > 85 { 8.0 } else { 0.5 },
                display_ms: if i > 85 { 4.0 } else { 0.3 },
                primitives: 120,
            })
            .collect();
        let summary = FrameSummary::from_samples(&samples, 16.67);
        assert_eq!(summary.count, 100);
        assert!((summary.p50_ms - 10.0).abs() < 0.25);
        assert!((summary.p95_ms - 19.0).abs() < 0.25);
        assert!((summary.max_ms - 20.0).abs() < 0.01);
        assert!(summary.late_frames > 0);
        assert!(summary.avg_layout_ms > 5.0);
        assert_eq!(summary.avg_primitives, 120);
    }

    #[test]
    fn parsers_and_markdown_omit_personal_data() {
        assert_eq!(parse_status_kb("VmRSS:\t   49152 kB\n", "VmRSS:"), Some(49152));
        assert_eq!(parse_status_kb("Pss:               32768 kB\n", "Pss:"), Some(32768));
        let proc = parse_proc_stat("42 (compositor) S 1 2 3 4 5 6 7 8 9 10 150 50 0 0").unwrap();
        assert_eq!(proc, ProcessLoad { name: "compositor".into(), ticks: 200 });

        let report = PerfReport {
            duration_secs: 30,
            budget_ms: 16.67,
            frames: FrameSummary::from_samples(
                &[FrameSample { frame_ms: 4.2, layout_ms: 0.4, display_ms: 0.3, primitives: 42 }],
                16.67,
            ),
            system: SystemSnapshot {
                version: version_string(),
                adapter: "AMD Radeon".into(),
                rss_kb: Some(40960),
                pss_kb: Some(25600),
                threads: Some(6),
                cpu_freq_mhz: Some(3200),
                cpu_temp_c: Some(54.5),
                busiest_processes: vec![proc],
            },
        };
        let md = report.to_markdown();
        assert!(md.contains("# Acanthus performance report"));
        assert!(md.contains("AMD Radeon"));
        assert!(md.contains("`compositor`"));
        if let Ok(home) = std::env::var("HOME") {
            assert!(!md.contains(&home), "report must not leak HOME path");
        }
    }
}
