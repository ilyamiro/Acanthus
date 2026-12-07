use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use acanthus::app::{
    BuildId, PluginContainment, PluginLoader, PluginRegistrar, install_crash_handler,
};
use acanthus::core::{PluginId, Signal, enter_plugin};
use acanthus::scene::{Fonts, NodeId, Scene};
use libloading::{Library, Symbol};

fn dylib_dir() -> PathBuf {
    std::env::current_exe()
        .expect("current exe")
        .parent()
        .expect("exe parent")
        .to_path_buf()
}

fn child_abort_mode(lib_path: &Path, report_dir: &Path) {
    let mut containment = PluginContainment::new();
    let pid = containment.register_plugin("panic-plugin");
    let blame = containment.blame_table();

    let ctx = install_crash_handler(report_dir.to_path_buf(), report_dir.join("crashes.json"));
    ctx.set_blamed_provider(move || blame.current_name());

    let lib = unsafe { Library::new(lib_path) }.expect("load panic-plugin");
    let abort_fn: Symbol<'_, extern "Rust" fn()> =
        unsafe { lib.get(b"panic_plugin_abort") }.expect("symbol panic_plugin_abort");
    let _enter = enter_plugin(pid);
    abort_fn();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--child-abort") {
        let lib_path = PathBuf::from(&args[2]);
        let report_dir = PathBuf::from(&args[3]);
        child_abort_mode(&lib_path, &report_dir);
        return;
    }

    let dir = dylib_dir();
    let example_so = dir.join("libexample_plugin.so");
    let panic_so = dir.join("libpanic_plugin.so");
    assert!(example_so.is_file(), "missing {}", example_so.display());
    assert!(panic_so.is_file(), "missing {}", panic_so.display());

    let host_id = BuildId::current();
    let mut loader = PluginLoader::new();
    let mut registrar = PluginRegistrar::new("example-plugin", ["Text".to_owned()]);
    loader
        .load_library(&example_so, &host_id, &mut registrar, false)
        .expect("load example-plugin");
    assert!(registrar.registered().contains("example-plugin.Badge"));
    assert!(registrar.registered().contains("example-plugin.Ticker"));

    let mut containment = PluginContainment::new();
    let example_pid = containment.register_plugin("example-plugin");
    let panic_pid = containment.register_plugin("panic-plugin");

    let example_lib = unsafe { Library::new(&example_so) }.expect("open example-plugin");
    let drive_signal: Symbol<'_, extern "Rust" fn(&Signal<i32>, i32) -> Option<PluginId>> =
        unsafe { example_lib.get(b"example_drive_signal") }.expect("symbol example_drive_signal");
    let build_badge: Symbol<'_, extern "Rust" fn(&mut Scene, NodeId, &str) -> NodeId> =
        unsafe { example_lib.get(b"example_build_badge") }.expect("symbol example_build_badge");

    let shared_counter = Signal::new(10i32);
    let seen_pid = containment
        .run_guarded(example_pid, || drive_signal(&shared_counter, 32))
        .expect("example plugin call succeeded");
    assert_eq!(shared_counter.get(), 42);
    assert_eq!(seen_pid, Some(example_pid));

    let mut scene = Scene::new(Fonts::new());
    let root = scene.root();
    let badge_id = containment
        .run_guarded(example_pid, || build_badge(&mut scene, root, "Plugin OK"))
        .expect("badge built");
    assert!(scene.get(badge_id).is_some());
    std::mem::forget(example_lib);

    let mut panic_reg = PluginRegistrar::new("panic-plugin", []);
    loader
        .load_library(&panic_so, &host_id, &mut panic_reg, false)
        .expect("load panic-plugin");

    let dropped_flag = Rc::new(Cell::new(false));
    let effect_signal = Signal::new(0i32);
    {
        let flag = dropped_flag.clone();
        let sig = effect_signal.clone();
        struct DropWatch(Rc<Cell<bool>>);
        impl Drop for DropWatch {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let watch = DropWatch(flag);
        containment.scope_mut(panic_pid).unwrap().effect(move || {
            let _ = (&watch, sig.get());
        });
    }

    let panic_lib = unsafe { Library::new(&panic_so) }.expect("open panic-plugin");
    let boom: Symbol<'_, extern "Rust" fn()> =
        unsafe { panic_lib.get(b"panic_plugin_boom") }.expect("symbol panic_plugin_boom");
    let outcome = containment.run_guarded(panic_pid, || boom());
    assert!(outcome.is_none(), "panic across dylib boundary must be caught");
    assert!(containment.is_quarantined("panic-plugin"));
    assert!(dropped_flag.get(), "quarantine must tear down the plugin scope");
    let events = containment.drain_events();
    assert_eq!(events.len(), 1);
    assert!(events[0].reason.contains("intentional plugin panic"));
    std::mem::forget(panic_lib);

    let tmp_dir = std::env::temp_dir().join(format!("acanthus-plugin-abort-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .arg("--child-abort")
        .arg(&panic_so)
        .arg(&tmp_dir)
        .status()
        .expect("spawn abort child");
    assert!(!status.success(), "aborted child must exit abnormally");
    let has_signal_report = std::fs::read_dir(&tmp_dir)
        .unwrap()
        .flatten()
        .any(|entry| {
            entry.file_name().to_string_lossy().starts_with("crash-signal-")
                && std::fs::read_to_string(entry.path())
                    .map(|body| body.contains("SIGABRT"))
                    .unwrap_or(false)
        });
    assert!(has_signal_report, "fatal signal handler must write SIGABRT report");
    let _ = std::fs::remove_dir_all(&tmp_dir);

    println!("ok    plugins (shared dylib load, signal/scene bridge, caught unwind quarantine, abort verified)");
}
