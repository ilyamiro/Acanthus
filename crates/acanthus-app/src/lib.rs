//! App framework: a module registry with ordered start, a typed map modules use to hand each
//! other values, and [`Slot`], the building block of demand-started shared services.
#![deny(missing_docs)]

/// Named action registry with verbs, aliases, exclusive groups and IPC dispatch.
pub mod actions;
/// Plugin panic containment, blame tracking, two-strikes safe mode and event-loop watchdog.
pub mod containment;
/// Crash reports, signal/panic handler and crash journal.
pub mod crash;
pub mod dismiss;
/// Compositor and portal global keybinding registration.
pub mod keybindings;
pub mod menu;
mod module;
/// Native plugin manifest, build-id verification, namespaced registrar and loader.
pub mod plugin;
pub mod popup;
/// Field performance report collector and Markdown formatter (`acanthus report`).
pub mod report;
mod slot;
pub mod testing;

pub use actions::{Actions, Verb};
pub use containment::{
    PluginBlameTable, PluginContainment, QuarantineEvent, StartupDecision, Watchdog, evaluate_startup_policy,
};
pub use crash::{CrashContext, CrashJournal, CrashRecord, distributor, install_crash_handler, version_string};
pub use keybindings::Keybindings;
pub use module::{Module, Provided, Running, start_all};
pub use plugin::{
    BuildId, DisabledPlugins, DiscoveredPlugin, PluginError, PluginExports, PluginLoader, PluginManifest,
    PluginRegistrar, discover_plugins, resolve_load_order,
};
pub use popup::Popup;
pub use report::{FrameSample, FrameSummary, PerfReport, ProcessLoad, SystemSnapshot};
pub use slot::Slot;
