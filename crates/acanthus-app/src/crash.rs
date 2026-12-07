use std::backtrace::Backtrace;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Distributor tag embedded at build time via `ACANTHUS_DISTRIBUTOR`, defaulting to `"upstream"`.
pub fn distributor() -> &'static str {
    option_env!("ACANTHUS_DISTRIBUTOR").unwrap_or("upstream")
}

/// Human-readable version line including the build distributor.
pub fn version_string() -> String {
    format!("acanthus {} ({})", env!("CARGO_PKG_VERSION"), distributor())
}

/// One recorded crash entry stored in `crashes.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashRecord {
    /// Unix timestamp in seconds when the crash happened.
    pub timestamp_secs: u64,
    /// Name of the plugin executing at the time of the crash, if any.
    pub blamed_plugin: Option<String>,
    /// Short summary of the panic, signal or watchdog timeout.
    pub reason: String,
    /// Path to the generated crash report file, if written.
    pub report_path: String,
}

/// Persistent crash journal backed by `crashes.json` in the state directory.
#[derive(Debug, Clone)]
pub struct CrashJournal {
    path: PathBuf,
    entries: Vec<CrashRecord>,
}

impl CrashJournal {
    /// Loads the journal from `path`, starting empty when the file does not exist or cannot be parsed.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let entries = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<CrashRecord>>(&raw).ok())
            .unwrap_or_default();
        CrashJournal { path, entries }
    }

    /// Path of the backing `crashes.json` file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// All recorded crashes in chronological order.
    pub fn entries(&self) -> &[CrashRecord] {
        &self.entries
    }

    /// Appends `entry` and writes the journal to disk.
    pub fn record(&mut self, entry: CrashRecord) -> io::Result<()> {
        self.entries.push(entry);
        if self.entries.len() > 256 {
            let excess = self.entries.len() - 256;
            self.entries.drain(..excess);
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.entries).map_err(io::Error::other)?;
        fs::write(&self.path, json)
    }

    /// Number of crashes recorded at or after `since_secs`.
    pub fn crashes_since(&self, since_secs: u64) -> usize {
        self.entries.iter().filter(|e| e.timestamp_secs >= since_secs).count()
    }

    /// Number of crashes blaming `plugin` recorded at or after `since_secs`.
    pub fn blamed_since(&self, plugin: &str, since_secs: u64) -> usize {
        self.entries
            .iter()
            .filter(|e| e.timestamp_secs >= since_secs && e.blamed_plugin.as_deref() == Some(plugin))
            .count()
    }

    /// Counts of crashes per blamed plugin recorded at or after `since_secs`.
    pub fn blamed_counts_since(&self, since_secs: u64) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for e in self.entries.iter().filter(|e| e.timestamp_secs >= since_secs) {
            if let Some(name) = &e.blamed_plugin {
                *counts.entry(name.clone()).or_insert(0) += 1;
            }
        }
        counts
    }
}

type BlamedProvider = Box<dyn Fn() -> Option<String> + Send + Sync>;

/// Shared runtime metadata included in crash reports.
pub struct CrashContext {
    report_dir: PathBuf,
    journal_path: PathBuf,
    stage: Mutex<String>,
    last_action: Mutex<String>,
    blamed_provider: Mutex<Option<BlamedProvider>>,
}

impl CrashContext {
    /// Creates a crash context writing reports to `report_dir` and journal entries to `journal_path`.
    pub fn new(report_dir: PathBuf, journal_path: PathBuf) -> Self {
        CrashContext {
            report_dir,
            journal_path,
            stage: Mutex::new("startup".to_owned()),
            last_action: Mutex::new("none".to_owned()),
            blamed_provider: Mutex::new(None),
        }
    }

    /// Records the current lifecycle stage or module name for crash reports.
    pub fn set_stage(&self, stage: impl Into<String>) {
        if let Ok(mut s) = self.stage.lock() {
            *s = stage.into();
        }
    }

    /// Records the most recent dispatched action for crash reports.
    pub fn set_last_action(&self, action: impl Into<String>) {
        if let Ok(mut a) = self.last_action.lock() {
            *a = action.into();
        }
    }

    /// Registers a callback that reports the name of the plugin currently executing, if any.
    pub fn set_blamed_provider(&self, provider: impl Fn() -> Option<String> + Send + Sync + 'static) {
        if let Ok(mut p) = self.blamed_provider.lock() {
            *p = Some(Box::new(provider));
        }
    }

    /// Writes a crash report and appends an entry to the crash journal.
    pub fn record_crash(&self, reason: &str, blamed_override: Option<&str>, backtrace: &str) -> io::Result<PathBuf> {
        let stage = self.stage.lock().map(|s| s.clone()).unwrap_or_default();
        let last_action = self.last_action.lock().map(|s| s.clone()).unwrap_or_default();
        let provider_blame = self.blamed_provider.lock().ok().and_then(|p| p.as_ref().and_then(|f| f()));
        let blamed = blamed_override.map(str::to_owned).or(provider_blame);
        let report_path =
            write_crash_report(&self.report_dir, reason, &stage, &last_action, blamed.as_deref(), backtrace)?;
        let mut journal = CrashJournal::load(&self.journal_path);
        let _ = journal.record(CrashRecord {
            timestamp_secs: now_secs(),
            blamed_plugin: blamed,
            reason: reason.to_owned(),
            report_path: report_path.display().to_string(),
        });
        Ok(report_path)
    }
}

/// Formats and writes a crash report file inside `report_dir`.
pub fn write_crash_report(
    report_dir: &Path,
    reason: &str,
    stage: &str,
    last_action: &str,
    blamed_plugin: Option<&str>,
    backtrace: &str,
) -> io::Result<PathBuf> {
    fs::create_dir_all(report_dir)?;
    let ts = now_secs();
    let pid = std::process::id();
    let path = report_dir.join(format!("crash-{ts}-{pid}.txt"));
    let body = format_crash_report(ts, pid, reason, stage, last_action, blamed_plugin, backtrace);
    fs::write(&path, body)?;
    Ok(path)
}

/// Renders a crash report body as plain text.
pub fn format_crash_report(
    timestamp_secs: u64,
    pid: u32,
    reason: &str,
    stage: &str,
    last_action: &str,
    blamed_plugin: Option<&str>,
    backtrace: &str,
) -> String {
    format!(
        "Acanthus crash report\n\
         version: {}\n\
         distributor: {}\n\
         timestamp: {timestamp_secs}\n\
         pid: {pid}\n\
         blamed_plugin: {}\n\
         stage: {stage}\n\
         last_action: {last_action}\n\
         reason: {reason}\n\n\
         backtrace:\n{backtrace}\n",
        env!("CARGO_PKG_VERSION"),
        distributor(),
        blamed_plugin.unwrap_or("none"),
    )
}

/// Current Unix timestamp in seconds.
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

static SIGNAL_REPORT_PATH: AtomicPtr<std::ffi::c_char> = AtomicPtr::new(std::ptr::null_mut());

#[cfg(unix)]
unsafe extern "C" {
    fn signal(sig: i32, handler: usize) -> usize;
    fn open(path: *const std::ffi::c_char, flags: i32, ...) -> i32;
    fn write(fd: i32, buf: *const std::ffi::c_void, count: usize) -> isize;
    fn close(fd: i32) -> i32;
    fn raise(sig: i32) -> i32;
}

#[cfg(unix)]
extern "C" fn fatal_signal_handler(sig: i32) {
    let msg: &[u8] = match sig {
        4 => b"acanthus fatal signal: SIGILL\n",
        6 => b"acanthus fatal signal: SIGABRT\n",
        7 => b"acanthus fatal signal: SIGBUS\n",
        8 => b"acanthus fatal signal: SIGFPE\n",
        11 => b"acanthus fatal signal: SIGSEGV\n",
        _ => b"acanthus fatal signal\n",
    };
    unsafe {
        let _ = write(2, msg.as_ptr().cast(), msg.len());
        let ptr = SIGNAL_REPORT_PATH.load(Ordering::Acquire);
        if !ptr.is_null() {
            let fd = open(ptr, 0x241, 0o600u32);
            if fd >= 0 {
                let _ = write(fd, msg.as_ptr().cast(), msg.len());
                let _ = close(fd);
            }
        }
        signal(sig, 0);
        let _ = raise(sig);
    }
}

/// Installs the panic hook and fatal POSIX signal handlers (`SIGSEGV`, `SIGABRT`, `SIGBUS`, `SIGFPE`, `SIGILL`) writing crash reports to `report_dir` and journal records to `journal_path`.
pub fn install_crash_handler(report_dir: PathBuf, journal_path: PathBuf) -> Arc<CrashContext> {
    let ctx = Arc::new(CrashContext::new(report_dir.clone(), journal_path));
    let hook_ctx = ctx.clone();
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = Backtrace::force_capture();
        let reason = info.to_string();
        let _ = hook_ctx.record_crash(&reason, None, &bt.to_string());
        prev(info);
    }));

    #[cfg(unix)]
    {
        let _ = fs::create_dir_all(&report_dir);
        let sig_path = report_dir.join(format!("crash-signal-{}.txt", std::process::id()));
        if let Ok(c_path) = std::ffi::CString::new(sig_path.to_string_lossy().as_bytes()) {
            let leaked = c_path.into_raw();
            let old = SIGNAL_REPORT_PATH.swap(leaked, Ordering::Release);
            if !old.is_null() {
                unsafe {
                    drop(std::ffi::CString::from_raw(old));
                }
            }
        }
        unsafe {
            for sig in [4, 6, 7, 8, 11] {
                signal(sig, fatal_signal_handler as *const () as usize);
            }
        }
    }

    ctx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_report_includes_distributor_and_blamed_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let journal_path = dir.path().join("crashes.json");
        let ctx = CrashContext::new(dir.path().to_path_buf(), journal_path.clone());
        ctx.set_stage("bar.clock");
        ctx.set_last_action("toggle calendar");
        ctx.set_blamed_provider(|| Some("clock-widget".to_owned()));

        let report_path = ctx.record_crash("index out of bounds", None, "frame 0: test").unwrap();
        let body = fs::read_to_string(&report_path).unwrap();
        assert!(body.contains(&format!("distributor: {}", distributor())));
        assert!(body.contains("blamed_plugin: clock-widget"));
        assert!(body.contains("stage: bar.clock"));
        assert!(body.contains("last_action: toggle calendar"));
        assert!(body.contains("index out of bounds"));

        let journal = CrashJournal::load(&journal_path);
        assert_eq!(journal.entries().len(), 1);
        assert_eq!(journal.entries()[0].blamed_plugin.as_deref(), Some("clock-widget"));
        assert_eq!(journal.blamed_since("clock-widget", 0), 1);
    }

    #[test]
    fn version_string_contains_distributor() {
        let v = version_string();
        assert!(v.contains("acanthus "));
        assert!(v.contains(distributor()));
    }
}
