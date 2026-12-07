use std::io::Write;
use std::path::{Path, PathBuf};

use acanthus_app::{DisabledPlugins, discover_plugins};

pub(crate) fn run(config_home: &Path, state_home: &Path, args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let (sub, tail) = args.split_first().ok_or("plugin takes list, info, enable or disable")?;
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
        other => Err(format!("unknown plugin subcommand `{other}`, use list, info, enable or disable")),
    }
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
    }
}
