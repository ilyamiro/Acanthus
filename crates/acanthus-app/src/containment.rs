use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use acanthus_core::{PluginId, Scope, current_plugin, enter_plugin};

use crate::crash::CrashJournal;
use crate::plugin::DisabledPlugins;

const TWO_STRIKES_WINDOW_SECS: u64 = 24 * 60 * 60;
const SAFE_MODE_WINDOW_SECS: u64 = 5 * 60;
const SAFE_MODE_QUIET_SECS: u64 = 10 * 60;
const SAFE_MODE_CRASH_THRESHOLD: usize = 3;

/// Notification emitted when a plugin is quarantined at runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuarantineEvent {
    /// Name of the quarantined plugin.
    pub plugin: String,
    /// Panic or error reason that triggered quarantine.
    pub reason: String,
}

/// Startup decision produced from [`CrashJournal`] and [`DisabledPlugins`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupDecision {
    /// Normal startup; plugins in `auto_disabled` were disabled by the two-strikes rule and plugins in `warned_once` had one blamed crash in the last 24 hours.
    Normal {
        /// Plugins newly auto-disabled after >= 2 blamed crashes in 24 hours.
        auto_disabled: Vec<String>,
        /// Plugins with exactly 1 blamed crash in 24 hours (loaded normally with a notification).
        warned_once: Vec<String>,
    },
    /// Safe mode: >= 3 crashes within 5 minutes (and fewer than 10 quiet minutes since the latest crash); no plugins are loaded.
    SafeMode {
        /// Number of recent crashes that triggered safe mode.
        recent_crashes: usize,
    },
}

/// Evaluates `TOOLCHAIN.md` §4 rule 3 against `journal` at `now_secs`, updating `disabled` for any two-strikes plugin.
pub fn evaluate_startup_policy(
    journal: &CrashJournal,
    disabled: &mut DisabledPlugins,
    now_secs: u64,
) -> StartupDecision {
    let entries = journal.entries();
    let recent_window = now_secs.saturating_sub(SAFE_MODE_WINDOW_SECS);
    let recent = journal.crashes_since(recent_window);
    if recent >= SAFE_MODE_CRASH_THRESHOLD {
        return StartupDecision::SafeMode { recent_crashes: recent };
    }
    if let Some(last) = entries.last()
        && now_secs.saturating_sub(last.timestamp_secs) < SAFE_MODE_QUIET_SECS
    {
        let burst_start = last.timestamp_secs.saturating_sub(SAFE_MODE_WINDOW_SECS);
        let burst = entries.iter().filter(|e| e.timestamp_secs >= burst_start).count();
        if burst >= SAFE_MODE_CRASH_THRESHOLD {
            return StartupDecision::SafeMode { recent_crashes: burst };
        }
    }

    let day_start = now_secs.saturating_sub(TWO_STRIKES_WINDOW_SECS);
    let counts = journal.blamed_counts_since(day_start);
    let mut auto_disabled = Vec::new();
    let mut warned_once = Vec::new();
    for (plugin, count) in counts {
        if count >= 2 {
            let _ = disabled.disable(&plugin);
            auto_disabled.push(plugin);
        } else if count == 1 {
            warned_once.push(plugin);
        }
    }
    StartupDecision::Normal { auto_disabled, warned_once }
}

/// Thread-safe table mapping [`PluginId`]s to plugin names so crash hooks and the watchdog can resolve [`current_plugin`].
#[derive(Debug, Default, Clone)]
pub struct PluginBlameTable {
    names: Arc<RwLock<HashMap<PluginId, String>>>,
}

impl PluginBlameTable {
    /// Creates an empty blame table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Associates `id` with `name`.
    pub fn insert(&self, id: PluginId, name: impl Into<String>) {
        if let Ok(mut map) = self.names.write() {
            map.insert(id, name.into());
        }
    }

    /// Looks up the plugin name for `id`.
    pub fn name_of(&self, id: PluginId) -> Option<String> {
        self.names.read().ok().and_then(|map| map.get(&id).cloned())
    }

    /// Resolves the currently executing plugin's name via [`current_plugin`].
    pub fn current_name(&self) -> Option<String> {
        current_plugin().and_then(|id| self.name_of(id))
    }
}

/// Manages per-plugin [`Scope`]s, `catch_unwind` boundaries and runtime quarantine.
pub struct PluginContainment {
    next_id: u32,
    blame: PluginBlameTable,
    scopes: HashMap<PluginId, (String, Scope)>,
    quarantined: HashSet<String>,
    events: Vec<QuarantineEvent>,
}

impl Default for PluginContainment {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginContainment {
    /// Creates a new containment manager.
    pub fn new() -> Self {
        PluginContainment {
            next_id: 1,
            blame: PluginBlameTable::new(),
            scopes: HashMap::new(),
            quarantined: HashSet::new(),
            events: Vec::new(),
        }
    }

    /// Shared blame table for wiring into [`crate::CrashContext::set_blamed_provider`] and [`Watchdog`].
    pub fn blame_table(&self) -> PluginBlameTable {
        self.blame.clone()
    }

    /// Registers a plugin and allocates a panic-contained [`Scope`] for it.
    pub fn register_plugin(&mut self, name: impl Into<String>) -> PluginId {
        let name = name.into();
        let id = PluginId::new(self.next_id).expect("plugin id overflow");
        self.next_id = self.next_id.checked_add(1).expect("plugin id overflow");
        self.blame.insert(id, name.clone());
        self.scopes.insert(id, (name, Scope::for_plugin(id)));
        id
    }

    /// Mutable access to a plugin's [`Scope`], or `None` once quarantined.
    pub fn scope_mut(&mut self, id: PluginId) -> Option<&mut Scope> {
        self.scopes.get_mut(&id).map(|(_, scope)| scope)
    }

    /// Runs `f` inside `id`'s blame guard and `catch_unwind`; if `f` panics, quarantines `id`, drops its [`Scope`] and returns `None`.
    pub fn run_guarded<R>(&mut self, id: PluginId, f: impl FnOnce() -> R) -> Option<R> {
        if !self.scopes.contains_key(&id) {
            return None;
        }
        let result = {
            let _guard = enter_plugin(id);
            catch_unwind(AssertUnwindSafe(f))
        };
        match result {
            Ok(val) => Some(val),
            Err(payload) => {
                let reason = if let Some(s) = payload.downcast_ref::<&str>() {
                    (*s).to_owned()
                } else if let Some(s) = payload.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "panic in plugin".to_owned()
                };
                self.quarantine(id, reason);
                None
            }
        }
    }

    /// Quarantines `id`, tearing down its [`Scope`] immediately and recording a [`QuarantineEvent`].
    pub fn quarantine(&mut self, id: PluginId, reason: impl Into<String>) {
        if let Some((name, scope)) = self.scopes.remove(&id) {
            drop(scope);
            self.quarantined.insert(name.clone());
            self.events.push(QuarantineEvent { plugin: name, reason: reason.into() });
        }
    }

    /// Whether `name` has been quarantined.
    pub fn is_quarantined(&self, name: &str) -> bool {
        self.quarantined.contains(name)
    }

    /// Drains pending quarantine notifications.
    pub fn drain_events(&mut self) -> Vec<QuarantineEvent> {
        std::mem::take(&mut self.events)
    }
}

/// Event-loop freeze watchdog (`TOOLCHAIN.md` §4 rule 4): fires `on_freeze` only when the loop stalls past `timeout` while executing plugin code.
pub struct Watchdog {
    origin: Instant,
    last_beat_ms: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Watchdog {
    /// Spawns a watchdog thread checking `beat()` timestamps every `check_interval`; if a stall exceeds `timeout` while [`current_plugin`] is set, invokes `on_freeze` with the blamed plugin name.
    pub fn spawn(
        timeout: Duration,
        check_interval: Duration,
        blame: PluginBlameTable,
        mut on_freeze: impl FnMut(String) + Send + 'static,
    ) -> Self {
        let origin = Instant::now();
        let last_beat_ms = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let w_beat = last_beat_ms.clone();
        let w_stop = stop.clone();
        let timeout_ms = timeout.as_millis() as u64;
        let join = thread::Builder::new()
            .name("acanthus-watchdog".into())
            .spawn(move || {
                while !w_stop.load(Ordering::Acquire) {
                    thread::sleep(check_interval);
                    if w_stop.load(Ordering::Acquire) {
                        break;
                    }
                    let now_ms = origin.elapsed().as_millis() as u64;
                    let beat = w_beat.load(Ordering::Acquire);
                    if now_ms.saturating_sub(beat) >= timeout_ms {
                        if let Some(plugin) = blame.current_name() {
                            on_freeze(plugin);
                            break;
                        }
                        tracing::warn!("event loop stalled outside plugin code");
                    }
                }
            })
            .expect("spawn watchdog thread");
        Watchdog { origin, last_beat_ms, stop, join: Some(join) }
    }

    /// Updates the event-loop heartbeat timestamp.
    pub fn beat(&self) {
        let now_ms = self.origin.elapsed().as_millis() as u64;
        self.last_beat_ms.store(now_ms, Ordering::Release);
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Mutex;

    use acanthus_core::{Signal, set_plugin_panic_handler};

    use super::*;
    use crate::crash::CrashRecord;

    #[test]
    fn panicking_plugin_entry_and_effect_are_caught_and_quarantined() {
        let containment = Rc::new(RefCell::new(PluginContainment::new()));
        let bad = containment.borrow_mut().register_plugin("bad-plugin");
        let good = containment.borrow_mut().register_plugin("good-plugin");

        let panic_containment = containment.clone();
        set_plugin_panic_handler(move |pid, msg| {
            panic_containment.borrow_mut().quarantine(pid, msg);
        });

        let trigger = Signal::new(0i32);
        let good_seen = Rc::new(RefCell::new(0i32));
        {
            let t = trigger.clone();
            containment.borrow_mut().scope_mut(bad).unwrap().effect(move || {
                if t.get() == 1 {
                    panic!("effect boom");
                }
            });
            let t = trigger.clone();
            let gs = good_seen.clone();
            containment.borrow_mut().scope_mut(good).unwrap().effect(move || {
                *gs.borrow_mut() = t.get();
            });
        }

        trigger.set(1);
        assert!(containment.borrow().is_quarantined("bad-plugin"));
        assert!(!containment.borrow().is_quarantined("good-plugin"));
        assert_eq!(*good_seen.borrow(), 1);

        let entry_bad = containment.borrow_mut().register_plugin("entry-crasher");
        let out = containment.borrow_mut().run_guarded(entry_bad, || -> i32 {
            panic!("entry boom");
        });
        assert!(out.is_none());
        assert!(containment.borrow().is_quarantined("entry-crasher"));
        assert_eq!(containment.borrow_mut().drain_events().len(), 2);
        acanthus_core::clear_plugin_panic_handler();
    }

    #[test]
    fn startup_policy_enforces_two_strikes_and_safe_mode() {
        let dir = tempfile::tempdir().unwrap();
        let mut journal = CrashJournal::load(dir.path().join("crashes.json"));
        let mut disabled = DisabledPlugins::load(dir.path().join("disabled.json"));

        journal
            .record(CrashRecord {
                timestamp_secs: 1000,
                blamed_plugin: Some("flaky".into()),
                reason: "panic".into(),
                report_path: String::new(),
            })
            .unwrap();
        assert_eq!(
            evaluate_startup_policy(&journal, &mut disabled, 1050),
            StartupDecision::Normal { auto_disabled: vec![], warned_once: vec!["flaky".into()] }
        );

        journal
            .record(CrashRecord {
                timestamp_secs: 2000,
                blamed_plugin: Some("flaky".into()),
                reason: "panic 2".into(),
                report_path: String::new(),
            })
            .unwrap();
        assert_eq!(
            evaluate_startup_policy(&journal, &mut disabled, 2050),
            StartupDecision::Normal { auto_disabled: vec!["flaky".into()], warned_once: vec![] }
        );
        assert!(disabled.is_disabled("flaky"));

        journal
            .record(CrashRecord {
                timestamp_secs: 2060,
                blamed_plugin: None,
                reason: "crash 3".into(),
                report_path: String::new(),
            })
            .unwrap();
        journal
            .record(CrashRecord {
                timestamp_secs: 2070,
                blamed_plugin: None,
                reason: "crash 4".into(),
                report_path: String::new(),
            })
            .unwrap();
        assert!(matches!(
            evaluate_startup_policy(&journal, &mut disabled, 2080),
            StartupDecision::SafeMode { recent_crashes: 3 }
        ));
    }

    #[test]
    fn watchdog_blames_only_when_stalled_inside_plugin_code() {
        let table = PluginBlameTable::new();
        let pid = PluginId::new(7).unwrap();
        table.insert(pid, "looper");
        let blamed = Arc::new(Mutex::new(None::<String>));
        let sink = blamed.clone();
        let wd = Watchdog::spawn(Duration::from_millis(60), Duration::from_millis(15), table, move |name| {
            *sink.lock().unwrap() = Some(name);
        });
        thread::sleep(Duration::from_millis(90));
        assert!(blamed.lock().unwrap().is_none(), "stall outside plugin code must not blame");

        wd.beat();
        {
            let _guard = enter_plugin(pid);
            thread::sleep(Duration::from_millis(120));
        }
        assert_eq!(blamed.lock().unwrap().as_deref(), Some("looper"));
    }
}
