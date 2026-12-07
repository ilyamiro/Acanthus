use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use libloading::{Library, Symbol};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Identifies the exact Acanthus engine build a host or native plugin was compiled against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildId {
    /// Engine crate version.
    pub version: String,
    /// Git commit or `"unknown"` when built outside git.
    pub commit: String,
    /// Compiler version tag.
    pub rustc: String,
    /// Enabled engine feature set.
    pub features: String,
    /// Panic strategy (`"unwind"` required for plugin containment).
    pub panic_strategy: String,
}

impl BuildId {
    /// Build identifier of the currently compiled Acanthus host or plugin.
    pub fn current() -> Self {
        BuildId {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            commit: option_env!("ACANTHUS_GIT_COMMIT").unwrap_or("dev").to_owned(),
            rustc: option_env!("ACANTHUS_RUSTC_VERSION").unwrap_or("pinned").to_owned(),
            features: option_env!("ACANTHUS_FEATURES").unwrap_or("default").to_owned(),
            panic_strategy: if cfg!(panic = "unwind") { "unwind" } else { "abort" }.to_owned(),
        }
    }

    /// Checks that a plugin's [`BuildId`] matches the host and uses `panic = "unwind"`.
    pub fn check_compatible(&self, plugin: &BuildId) -> Result<(), PluginError> {
        if plugin.panic_strategy != "unwind" {
            return Err(PluginError::AbortPanicStrategy(plugin.panic_strategy.clone()));
        }
        if self != plugin {
            return Err(PluginError::BuildIdMismatch { host: self.summary(), plugin: plugin.summary() });
        }
        Ok(())
    }

    /// Compact one-line summary of the build identifier.
    pub fn summary(&self) -> String {
        format!("{}+{}+{}+{}+{}", self.version, self.commit, self.rustc, self.features, self.panic_strategy)
    }
}

/// Errors produced when discovering, ordering, validating or loading native plugins.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PluginError {
    /// Reading or parsing `plugin.toml` failed.
    #[error("invalid plugin manifest: {0}")]
    Manifest(String),
    /// A required dependency plugin is missing.
    #[error("plugin `{plugin}` requires missing plugin `{dependency}`")]
    MissingDependency {
        /// Plugin declaring the requirement.
        plugin: String,
        /// Missing dependency name.
        dependency: String,
    },
    /// A cyclic dependency was found among plugin manifests.
    #[error("cyclic plugin dependency involving `{0}`")]
    Cycle(String),
    /// Plugin was compiled with `panic = "abort"` instead of `"unwind"`.
    #[error("plugin panic strategy must be `unwind`, got `{0}`")]
    AbortPanicStrategy(String),
    /// Host and plugin build identifiers do not match.
    #[error("plugin build id mismatch: host `{host}`, plugin `{plugin}`")]
    BuildIdMismatch {
        /// Host build summary.
        host: String,
        /// Plugin build summary.
        plugin: String,
    },
    /// A plugin attempted to register a symbol that collides with a built-in or another plugin.
    #[error("plugin registration collision on `{0}`")]
    Collision(String),
    /// Loading the shared library or looking up its entry points failed.
    #[error("cannot load plugin library: {0}")]
    Load(String),
    /// The plugin's `acanthus_register` callback failed or panicked.
    #[error("plugin registration failed: {0}")]
    Register(String),
}

/// Declared exports in a `plugin.toml` manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginExports {
    /// Component names exported by the plugin.
    pub components: Vec<String>,
    /// Service names exported by the plugin.
    pub services: Vec<String>,
    /// Action names exported by the plugin.
    pub actions: Vec<String>,
    /// Module names exported by the plugin.
    pub modules: Vec<String>,
}

/// Metadata parsed from `<plugin-dir>/plugin.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Unique plugin name (used as namespace prefix).
    pub name: String,
    /// Plugin semantic version string.
    pub version: String,
    /// Expected Acanthus build identifier or version string.
    pub acanthus: String,
    /// Human-readable description.
    pub description: String,
    /// Other plugins that must be loaded before this one.
    pub requires: Vec<String>,
    /// Declared exports for listing and diagnostics.
    pub exports: PluginExports,
}

impl PluginManifest {
    /// Parses a `plugin.toml` manifest string.
    pub fn parse(source: &str) -> Result<Self, PluginError> {
        let mut name = String::new();
        let mut version = String::new();
        let mut acanthus = String::new();
        let mut description = String::new();
        let mut requires = Vec::new();
        let mut exports = PluginExports::default();
        let mut section = "";

        for (idx, raw_line) in source.lines().enumerate() {
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = sec.trim();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                return Err(PluginError::Manifest(format!("line {}: expected key = value", idx + 1)));
            };
            let key = k.trim();
            let val = v.trim();
            match (section, key) {
                ("", "name") => name = parse_toml_string(val, idx + 1)?,
                ("", "version") => version = parse_toml_string(val, idx + 1)?,
                ("", "acanthus") => acanthus = parse_toml_string(val, idx + 1)?,
                ("", "description") => description = parse_toml_string(val, idx + 1)?,
                ("", "requires") => requires = parse_toml_string_list(val, idx + 1)?,
                ("exports", "components") => exports.components = parse_toml_string_list(val, idx + 1)?,
                ("exports", "services") => exports.services = parse_toml_string_list(val, idx + 1)?,
                ("exports", "actions") => exports.actions = parse_toml_string_list(val, idx + 1)?,
                ("exports", "modules") => exports.modules = parse_toml_string_list(val, idx + 1)?,
                _ => {}
            }
        }

        if name.is_empty() {
            return Err(PluginError::Manifest("missing required `name` field".into()));
        }
        if name.contains('.') || name.contains('/') || name.contains(' ') {
            return Err(PluginError::Manifest(format!("invalid plugin name `{name}`")));
        }
        if version.is_empty() {
            return Err(PluginError::Manifest("missing required `version` field".into()));
        }
        Ok(PluginManifest { name, version, acanthus, description, requires, exports })
    }

    /// Reads and parses `plugin.toml` from `dir`.
    pub fn from_dir(dir: &Path) -> Result<Self, PluginError> {
        let path = dir.join("plugin.toml");
        let raw = fs::read_to_string(&path).map_err(|e| PluginError::Manifest(format!("{}: {e}", path.display())))?;
        Self::parse(&raw)
    }

    /// Expected shared-library filename for this plugin (`lib<name>.so`).
    pub fn library_filename(&self) -> String {
        let safe = self.name.replace('-', "_");
        format!("lib{safe}.so")
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..i],
            _ => {}
        }
    }
    line
}

fn parse_toml_string(val: &str, line: usize) -> Result<String, PluginError> {
    let inner = val
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| PluginError::Manifest(format!("line {line}: expected quoted string")))?;
    Ok(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
}

fn parse_toml_string_list(val: &str, line: usize) -> Result<Vec<String>, PluginError> {
    let inner = val
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| PluginError::Manifest(format!("line {line}: expected string list")))?
        .trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    inner.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|item| parse_toml_string(item, line)).collect()
}

/// Topologically orders `manifests` so every plugin loads after all entries in its `requires` list.
pub fn resolve_load_order(manifests: &[PluginManifest]) -> Result<Vec<usize>, PluginError> {
    let by_name: HashMap<&str, usize> = manifests.iter().enumerate().map(|(i, m)| (m.name.as_str(), i)).collect();
    let mut state = vec![0u8; manifests.len()];
    let mut order = Vec::with_capacity(manifests.len());

    fn visit(
        idx: usize,
        manifests: &[PluginManifest],
        by_name: &HashMap<&str, usize>,
        state: &mut [u8],
        order: &mut Vec<usize>,
    ) -> Result<(), PluginError> {
        match state[idx] {
            2 => return Ok(()),
            1 => return Err(PluginError::Cycle(manifests[idx].name.clone())),
            _ => {}
        }
        state[idx] = 1;
        for req in &manifests[idx].requires {
            let dep_name = req.split_whitespace().next().unwrap_or(req.as_str());
            let Some(&dep_idx) = by_name.get(dep_name) else {
                return Err(PluginError::MissingDependency {
                    plugin: manifests[idx].name.clone(),
                    dependency: dep_name.to_owned(),
                });
            };
            visit(dep_idx, manifests, by_name, state, order)?;
        }
        state[idx] = 2;
        order.push(idx);
        Ok(())
    }

    for i in 0..manifests.len() {
        visit(i, manifests, &by_name, &mut state, &mut order)?;
    }
    Ok(order)
}

/// Namespaced registration surface handed to a plugin's `acanthus_register` entry point.
#[derive(Debug, Default)]
pub struct PluginRegistrar {
    namespace: String,
    builtins: HashSet<String>,
    registered: BTreeSet<String>,
}

impl PluginRegistrar {
    /// Creates a registrar for `namespace` that refuses collisions with `builtins` or earlier registrations.
    pub fn new(namespace: impl Into<String>, builtins: impl IntoIterator<Item = String>) -> Self {
        PluginRegistrar {
            namespace: namespace.into(),
            builtins: builtins.into_iter().collect(),
            registered: BTreeSet::new(),
        }
    }

    /// Registers a named export under `<namespace>.<item>`, failing on collision with a built-in or existing registration.
    pub fn register(&mut self, item: &str) -> Result<String, PluginError> {
        if self.builtins.contains(item) {
            return Err(PluginError::Collision(item.to_owned()));
        }
        let qualified = format!("{}.{item}", self.namespace);
        if self.builtins.contains(&qualified) || !self.registered.insert(qualified.clone()) {
            return Err(PluginError::Collision(qualified));
        }
        Ok(qualified)
    }

    /// All qualified names registered so far.
    pub fn registered(&self) -> &BTreeSet<String> {
        &self.registered
    }
}

/// A discovered plugin directory on disk together with its parsed manifest and enabled status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPlugin {
    /// Directory containing `plugin.toml` and the shared library.
    pub dir: PathBuf,
    /// Parsed manifest.
    pub manifest: PluginManifest,
    /// Full path to the expected `.so` file.
    pub library: PathBuf,
    /// Whether the plugin is currently enabled.
    pub enabled: bool,
}

/// Persistent set of disabled plugin names stored in `disabled-plugins.json`.
#[derive(Debug, Clone)]
pub struct DisabledPlugins {
    path: PathBuf,
    names: BTreeSet<String>,
}

impl DisabledPlugins {
    /// Loads the disabled plugin set from `path`.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let names = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<BTreeSet<String>>(&raw).ok())
            .unwrap_or_default();
        DisabledPlugins { path, names }
    }

    /// Whether `name` is currently disabled.
    pub fn is_disabled(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// Marks `name` disabled and persists the file.
    pub fn disable(&mut self, name: &str) -> std::io::Result<()> {
        self.names.insert(name.to_owned());
        self.save()
    }

    /// Marks `name` enabled and persists the file.
    pub fn enable(&mut self, name: &str) -> std::io::Result<()> {
        self.names.remove(name);
        self.save()
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.names).map_err(std::io::Error::other)?;
        fs::write(&self.path, json)
    }
}

/// Discovers valid plugins across `search_dirs` (first match per name wins) and annotates enabled state.
pub fn discover_plugins(search_dirs: &[PathBuf], disabled: &DisabledPlugins) -> Vec<DiscoveredPlugin> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for root in search_dirs {
        let Ok(entries) = fs::read_dir(root) else { continue };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for dir in dirs {
            let Ok(manifest) = PluginManifest::from_dir(&dir) else { continue };
            if !seen.insert(manifest.name.clone()) {
                continue;
            }
            let library = dir.join(manifest.library_filename());
            let enabled = !disabled.is_disabled(&manifest.name);
            found.push(DiscoveredPlugin { dir, manifest, library, enabled });
        }
    }
    found
}

/// Loader for native Acanthus plugins using `libloading`; loaded libraries are intentionally never unloaded.
#[derive(Debug, Default)]
pub struct PluginLoader {
    dev_reloads: usize,
    loaded: Vec<String>,
}

impl PluginLoader {
    /// Creates an empty loader.
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads `library_path`, verifies its `acanthus_build_id` matches `host_id`, calls `acanthus_register`, and leaks the library handle so code pages stay mapped.
    pub fn load_library(
        &mut self,
        library_path: &Path,
        host_id: &BuildId,
        registrar: &mut PluginRegistrar,
        dev_reload: bool,
    ) -> Result<(), PluginError> {
        let lib = unsafe { Library::new(library_path) }.map_err(|e| PluginError::Load(e.to_string()))?;
        let build_id: BuildId = unsafe {
            let sym: Symbol<'_, extern "Rust" fn() -> BuildId> =
                lib.get(b"acanthus_build_id").map_err(|e| PluginError::Load(e.to_string()))?;
            sym()
        };
        host_id.check_compatible(&build_id)?;

        type RegisterFn = extern "Rust" fn(&mut PluginRegistrar) -> Result<(), String>;
        let reg_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            let sym: Symbol<'_, RegisterFn> =
                lib.get(b"acanthus_register").map_err(|e| PluginError::Load(e.to_string()))?;
            sym(registrar).map_err(PluginError::Register)
        }));
        match reg_result {
            Ok(Ok(())) => {
                std::mem::forget(lib);
                if dev_reload {
                    self.dev_reloads += 1;
                    if self.dev_reloads > 20 {
                        tracing::warn!(
                            "dev plugin reload count reached {}; restart acanthus to reclaim leaked libraries",
                            self.dev_reloads
                        );
                    }
                }
                self.loaded.push(library_path.display().to_string());
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(PluginError::Register("plugin panicked inside acanthus_register".into())),
        }
    }

    /// Paths of all libraries successfully loaded so far.
    pub fn loaded(&self) -> &[String] {
        &self.loaded
    }
}

/// Declares the standard `acanthus_build_id` and `acanthus_register` entry points for a native Acanthus plugin crate.
#[macro_export]
macro_rules! plugin {
    ($register:path) => {
        #[unsafe(no_mangle)]
        pub extern "Rust" fn acanthus_build_id() -> $crate::plugin::BuildId {
            $crate::plugin::BuildId::current()
        }

        #[unsafe(no_mangle)]
        pub extern "Rust" fn acanthus_register(registrar: &mut $crate::plugin::PluginRegistrar) -> Result<(), String> {
            $register(registrar)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_parses_and_toposort_orders_dependencies() {
        let base = PluginManifest::parse(
            r#"
name = "core-icons"
version = "0.2.0"
acanthus = "0.1.0"
description = "Shared icon helpers"
requires = []

[exports]
components = ["Icon"]
"#,
        )
        .unwrap();
        let weather = PluginManifest::parse(
            r#"
name = "weather"
version = "1.0.0"
acanthus = "0.1.0"
description = "Weather widget"
requires = ["core-icons"]

[exports]
components = ["Forecast"]
services = ["WeatherService"]
"#,
        )
        .unwrap();

        let order = resolve_load_order(&[weather.clone(), base.clone()]).unwrap();
        assert_eq!(order, vec![1, 0]);
        assert_eq!(weather.exports.components, vec!["Forecast"]);
        assert_eq!(base.library_filename(), "libcore_icons.so");
    }

    #[test]
    fn toposort_rejects_cycles_and_missing_dependencies() {
        let a = PluginManifest::parse("name = \"a\"\nversion = \"1.0\"\nrequires = [\"b\"]\n").unwrap();
        let b = PluginManifest::parse("name = \"b\"\nversion = \"1.0\"\nrequires = [\"a\"]\n").unwrap();
        assert!(matches!(resolve_load_order(&[a, b]), Err(PluginError::Cycle(_))));

        let c = PluginManifest::parse("name = \"c\"\nversion = \"1.0\"\nrequires = [\"missing\"]\n").unwrap();
        assert!(matches!(
            resolve_load_order(&[c]),
            Err(PluginError::MissingDependency { ref plugin, ref dependency }) if plugin == "c" && dependency == "missing"
        ));
    }

    #[test]
    fn build_id_rejects_abort_and_mismatch_and_registrar_blocks_collisions() {
        let host = BuildId::current();
        assert!(host.check_compatible(&host).is_ok());

        let mut abort_id = host.clone();
        abort_id.panic_strategy = "abort".into();
        assert!(matches!(host.check_compatible(&abort_id), Err(PluginError::AbortPanicStrategy(_))));

        let mut old_id = host.clone();
        old_id.commit = "deadbeef".into();
        assert!(matches!(host.check_compatible(&old_id), Err(PluginError::BuildIdMismatch { .. })));

        let mut reg = PluginRegistrar::new("clock", ["Text".to_owned()]);
        assert_eq!(reg.register("Face").unwrap(), "clock.Face");
        assert!(matches!(reg.register("Face"), Err(PluginError::Collision(_))));
        assert!(matches!(reg.register("Text"), Err(PluginError::Collision(_))));
    }
}
