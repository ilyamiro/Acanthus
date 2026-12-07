use std::fs;
use std::path::Path;

pub struct MemoryStats {
    pub pss_kb: u64,
    pub rss_kb: u64,
    pub threads: u64,
}

pub fn parse_proc_field(text: &str, key: &str) -> Option<u64> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            return rest.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

pub fn read_self_memory() -> MemoryStats {
    let smaps = fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    MemoryStats {
        pss_kb: parse_proc_field(&smaps, "Pss:").unwrap_or(0),
        rss_kb: parse_proc_field(&status, "VmRSS:").unwrap_or(0),
        threads: parse_proc_field(&status, "Threads:").unwrap_or(1),
    }
}

pub fn file_size_mb(path: &Path) -> Option<f64> {
    let meta = fs::metadata(path).ok()?;
    Some(meta.len() as f64 / (1024.0 * 1024.0))
}

pub fn report(root: &Path) -> String {
    let mem = read_self_memory();
    let mut out = String::new();
    out.push_str("# Acanthus baseline snapshot\n\n");
    out.push_str(&format!(
        "- xtask process: PSS {:.2} MB, RSS {:.2} MB, threads {}\n",
        mem.pss_kb as f64 / 1024.0,
        mem.rss_kb as f64 / 1024.0,
        mem.threads
    ));
    let binaries = [
        ("static debug `hello-bar`", root.join("target/debug/hello-bar")),
        ("static debug `acanthus`", root.join("target/debug/acanthus")),
        ("static release `hello-bar`", root.join("target/release/hello-bar")),
        ("static release `acanthus`", root.join("target/release/acanthus")),
        ("shared debug `libacanthus_dylib.so`", root.join("plugins/target/debug/libacanthus_dylib.so")),
        ("shared debug `plugin-host-test`", root.join("plugins/target/debug/plugin-host-test")),
    ];
    for (label, path) in binaries {
        if let Some(mb) = file_size_mb(&path) {
            out.push_str(&format!("- {label}: {mb:.2} MB\n"));
        }
    }
    out.push_str("\nReference budgets (`ENGINE.md` §8): composite PSS <= 150 MB (QML baseline 497 MB RSS, 49 threads), clock-only bar frame <= 0.3 ms, first frame <= 150 ms, idle CPU = 0%.\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_smaps_and_status_fields() {
        let smaps = "Rss:               12340 kB\nPss:                9120 kB\n";
        let status = "Name:\tacanthus\nThreads:\t4\nVmRSS:\t   12340 kB\n";
        assert_eq!(parse_proc_field(smaps, "Pss:"), Some(9120));
        assert_eq!(parse_proc_field(status, "VmRSS:"), Some(12340));
        assert_eq!(parse_proc_field(status, "Threads:"), Some(4));
        assert_eq!(parse_proc_field(status, "Missing:"), None);
    }
}
