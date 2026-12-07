use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use acanthus_app::{DisabledPlugins, PluginManifest, discover_plugins};

pub(crate) fn run(config_home: &Path, state_home: &Path, args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let (sub, tail) = args.split_first().ok_or("plugin takes list, info, enable, disable or build")?;
    let mut search_dirs = vec![config_home.join("acanthus").join("plugins")];
    if let Ok(data_dirs) = std::env::var("XDG_DATA_DIRS") {
        for dir in data_dirs.split(':').filter(|s| !s.is_empty()) {
            search_dirs.push(PathBuf::from(dir).join("acanthus").join("plugins"));
        }
    }
    let disabled_path = state_home.join("acanthus").join("disabled-plugins.json");
    let mut disabled = DisabledPlugins::load(&disabled_path);

    match sub.as_str() {
        "list" => {
            if !tail.is_empty() {
                return Err("plugin list takes no arguments".into());
            }
            let plugins = discover_plugins(&search_dirs, &disabled);
            for p in plugins {
                let state = if p.enabled { "enabled" } else { "disabled" };
                let _ = writeln!(out, "{}\t{}\t{}\t{}", p.manifest.name, p.manifest.version, state, p.dir.display());
            }
            Ok(0)
        }
        "info" => {
            let [name] = tail else { return Err("plugin info expects NAME".into()) };
            let plugins = discover_plugins(&search_dirs, &disabled);
            let Some(p) = plugins.into_iter().find(|p| p.manifest.name == *name) else {
                return Err(format!("unknown plugin `{name}`"));
            };
            let _ = writeln!(out, "name: {}", p.manifest.name);
            let _ = writeln!(out, "version: {}", p.manifest.version);
            let _ = writeln!(out, "enabled: {}", p.enabled);
            let _ = writeln!(out, "acanthus: {}", p.manifest.acanthus);
            let _ = writeln!(out, "description: {}", p.manifest.description);
            let _ = writeln!(out, "requires: {}", p.manifest.requires.join(", "));
            let _ = writeln!(out, "library: {}", p.library.display());
            Ok(0)
        }
        "enable" => {
            let [name] = tail else { return Err("plugin enable expects NAME".into()) };
            disabled.enable(name).map_err(|e| e.to_string())?;
            let _ = writeln!(out, "enabled {name}");
            Ok(0)
        }
        "disable" => {
            let [name] = tail else { return Err("plugin disable expects NAME".into()) };
            disabled.disable(name).map_err(|e| e.to_string())?;
            let _ = writeln!(out, "disabled {name}");
            Ok(0)
        }
        "build" => build_plugin(tail, out),
        other => Err(format!("unknown plugin subcommand `{other}`, use list, info, enable, disable or build")),
    }
}

fn build_plugin(args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let mut dir = PathBuf::from(".");
    let mut release = true;
    let mut out_dir: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dev" => release = false,
            "--out" => out_dir = Some(PathBuf::from(it.next().ok_or("--out needs a directory")?)),
            other if other.starts_with('-') => return Err(format!("unknown flag `{other}`")),
            other => dir = PathBuf::from(other),
        }
    }
    let manifest = PluginManifest::from_dir(&dir).map_err(|e| e.to_string())?;
    let cargo_toml = dir.join("Cargo.toml");
    if !cargo_toml.is_file() {
        return Err(format!("no Cargo.toml in {}", dir.display()));
    }
    let mut cmd = Command::new("cargo");
    cmd.arg("build").arg("--manifest-path").arg(&cargo_toml);
    if release {
        cmd.arg("--release");
    }
    let status = cmd.status().map_err(|e| format!("failed to run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build failed with status {}", status));
    }
    let profile = if release { "release" } else { "debug" };
    let lib_name = manifest.library_filename();
    let built = find_built_library(&dir, profile, &lib_name)
        .ok_or_else(|| format!("built library `{lib_name}` not found under target/{profile}"))?;
    let dest_dir = out_dir.unwrap_or_else(|| dir.clone());
    std::fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
    let dest = dest_dir.join(&lib_name);
    if built != dest {
        std::fs::copy(&built, &dest).map_err(|e| format!("copy {} to {}: {e}", built.display(), dest.display()))?;
    }
    if dest_dir != dir {
        let _ = std::fs::copy(dir.join("plugin.toml"), dest_dir.join("plugin.toml"));
    }
    let _ = writeln!(out, "built {} -> {}", manifest.name, dest.display());
    Ok(0)
}

fn find_built_library(dir: &Path, profile: &str, lib_name: &str) -> Option<PathBuf> {
    let mut cur = dir.canonicalize().ok()?;
    for _ in 0..4 {
        let candidate = cur.join("target").join(profile).join(lib_name);
        if candidate.is_file() {
            return Some(candidate);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_cli_lists_inspects_disables_and_enables() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("cfg");
        let state = tmp.path().join("state");
        let pdir = cfg.join("acanthus/plugins/demo");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(
            pdir.join("plugin.toml"),
            "name = \"demo\"\nversion = \"0.1.0\"\nacanthus = \"0.1.0\"\ndescription = \"Demo plugin\"\n",
        )
        .unwrap();

        let mut out = Vec::new();
        assert_eq!(run(&cfg, &state, &["list".into()], &mut out).unwrap(), 0);
        assert!(String::from_utf8(out).unwrap().contains("demo\t0.1.0\tenabled"));

        let mut out = Vec::new();
        assert_eq!(run(&cfg, &state, &["disable".into(), "demo".into()], &mut out).unwrap(), 0);

        let mut out = Vec::new();
        assert_eq!(run(&cfg, &state, &["info".into(), "demo".into()], &mut out).unwrap(), 0);
        let info = String::from_utf8(out).unwrap();
        assert!(info.contains("enabled: false") && info.contains("Demo plugin"));

        let mut out = Vec::new();
        assert_eq!(run(&cfg, &state, &["enable".into(), "demo".into()], &mut out).unwrap(), 0);
        let mut out = Vec::new();
        assert_eq!(run(&cfg, &state, &["list".into()], &mut out).unwrap(), 0);
        assert!(String::from_utf8(out).unwrap().contains("demo\t0.1.0\tenabled"));

        let mut out = Vec::new();
        let err = run(&cfg, &state, &["build".into(), pdir.display().to_string()], &mut out).unwrap_err();
        assert!(err.contains("no Cargo.toml"));
    }
}
