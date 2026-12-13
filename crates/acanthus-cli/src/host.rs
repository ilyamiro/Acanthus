use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use acanthus_app::{
    Actions, BuildId, CrashJournal, DisabledPlugins, FrameSample, FrameSummary, PerfReport, PluginLoader,
    PluginManifest, PluginRegistrar, StartupDecision, SystemSnapshot, discover_plugins, evaluate_startup_policy,
    install_crash_handler, resolve_load_order,
};
use acanthus_core::Color;
use acanthus_io::{IpcClient, IpcRegistry, IpcServer};
use acanthus_markup::{Functions, Hot, Value, bind_actions, bind_i18n};
use acanthus_runtime::{I18n, Theme, system_language};
use acanthus_wayland::{App, WindowConfig};
use acanthus_widgets::standard_registry;
use rustix::process::{Pid, Signal, kill_process, test_kill_process};
use serde_json::{Value as JsonValue, json};

#[cfg(test)]
use crate::Declared;
use crate::services::HostGlobals;

pub(crate) const DEFAULT_NAME: &str = "default";
const FILE: &str = "shell.acn";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Instance {
    pub pid: u32,
    pub name: String,
    pub config: PathBuf,
    pub socket: Option<PathBuf>,
    pub log: Option<PathBuf>,
}

pub(crate) fn resolve_config(config_home: &Path, spec: Option<&str>) -> Result<PathBuf, String> {
    let named = |name: &str| config_home.join("acanthus").join(name).join(FILE);
    let path = match spec {
        None => named(DEFAULT_NAME),
        Some(spec) if Path::new(spec).is_dir() => Path::new(spec).join(FILE),
        Some(spec) if Path::new(spec).is_file() => PathBuf::from(spec),
        Some(spec) => named(spec),
    };
    if path.is_file() { Ok(path) } else { Err(format!("no configuration at {}", path.display())) }
}

fn alive(pid: u32) -> bool {
    i32::try_from(pid).ok().and_then(Pid::from_raw).is_some_and(|pid| test_kill_process(pid).is_ok())
}

pub(crate) fn list(dir: &Path) -> Vec<Instance> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if !alive(pid) {
            let _ = std::fs::remove_file(entry.path());
            continue;
        }
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        let field = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        found.push(Instance {
            pid,
            name: field("name").unwrap_or_default(),
            config: PathBuf::from(field("config").unwrap_or_default()),
            socket: field("socket").map(PathBuf::from),
            log: field("log").map(PathBuf::from),
        });
    }
    found.sort_by_key(|i| i.pid);
    found
}

pub(crate) fn resolve_instance(dir: &Path, pid: Option<u32>, name: Option<&str>) -> Result<Instance, String> {
    let instances = list(dir);
    if let Some(pid) = pid {
        return instances
            .into_iter()
            .find(|i| i.pid == pid)
            .ok_or_else(|| format!("no running instance with pid {pid}"));
    }
    if let Some(name) = name {
        let exact: Vec<Instance> = instances.iter().filter(|i| i.name == name).cloned().collect();
        if exact.len() == 1 {
            return Ok(exact.into_iter().next().unwrap());
        }
        if exact.len() > 1 {
            return Err(format!("multiple instances named `{name}`, pass --pid"));
        }
        let sub: Vec<Instance> = instances.into_iter().filter(|i| i.name.contains(name)).collect();
        return match sub.len() {
            1 => Ok(sub.into_iter().next().unwrap()),
            0 => Err(format!("no running instance matching `{name}`")),
            _ => Err(format!("multiple instances match `{name}`, pass --pid")),
        };
    }
    match instances.len() {
        1 => Ok(instances.into_iter().next().unwrap()),
        0 => Err("no running acanthus instance".to_owned()),
        _ => Err("multiple running instances, pass --pid PID or -n NAME".to_owned()),
    }
}

pub(crate) struct Registration {
    path: PathBuf,
    pub(crate) socket: PathBuf,
    pub(crate) log: PathBuf,
}

impl Registration {
    pub(crate) fn create(dir: &Path, name: &str, config: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let pid = std::process::id();
        let path = dir.join(pid.to_string());
        let socket = dir.join(format!("{pid}.sock"));
        let log = dir.join(format!("{pid}.log"));
        let text =
            format!("name={name}\nconfig={}\nsocket={}\nlog={}\n", config.display(), socket.display(), log.display());
        std::fs::write(&path, text)?;
        Ok(Self { path, socket, log })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RunArgs {
    pub spec: Option<String>,
    pub name: Option<String>,
    pub size: (u32, u32),
    pub reduced_motion: bool,
    pub daemon: bool,
    pub supervise: bool,
    pub safe_mode: bool,
}

pub(crate) fn parse_size(value: &str) -> Result<(u32, u32), String> {
    value
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .ok_or_else(|| "--size needs WxH".into())
}

pub(crate) fn parse_run_args(args: &[String]) -> Result<RunArgs, String> {
    let mut parsed = RunArgs {
        spec: None,
        name: None,
        size: (640, 480),
        reduced_motion: false,
        daemon: false,
        supervise: false,
        safe_mode: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut next = |what: &str| it.next().cloned().ok_or_else(|| format!("{a} needs {what}"));
        match a.as_str() {
            "-c" | "-p" => parsed.spec = Some(next("a configuration")?),
            "-n" => parsed.name = Some(next("a name")?),
            "-d" => parsed.daemon = true,
            "--supervise" => parsed.supervise = true,
            "--safe-mode" => parsed.safe_mode = true,
            "--size" => parsed.size = parse_size(&next("WxH")?)?,
            "--reduced-motion" => parsed.reduced_motion = true,
            _ if a.starts_with('-') => return Err(format!("unknown flag {a}")),
            _ if parsed.spec.is_none() => parsed.spec = Some(a.clone()),
            _ => return Err(format!("unexpected argument {a}")),
        }
    }
    Ok(parsed)
}

#[derive(Debug, Default)]
pub(crate) struct HostPluginStartup {
    pub safe_mode: bool,
    pub auto_disabled: Vec<String>,
    pub ordered: Vec<String>,
    pub loaded: Vec<String>,
    pub errors: Vec<(String, String)>,
}

pub(crate) fn load_host_plugins(
    config_home: &Path,
    state_home: &Path,
    force_safe_mode: bool,
    builtins: &[String],
    now_secs: u64,
) -> HostPluginStartup {
    let journal = CrashJournal::load(state_home.join("acanthus").join("crashes.json"));
    let mut disabled = DisabledPlugins::load(state_home.join("acanthus").join("disabled-plugins.json"));
    let decision = evaluate_startup_policy(&journal, &mut disabled, now_secs);
    let mut startup = HostPluginStartup::default();
    match decision {
        StartupDecision::SafeMode { recent_crashes } => {
            startup.safe_mode = true;
            startup
                .errors
                .push(("*".to_owned(), format!("safe mode after {recent_crashes} recent crashes; plugins disabled")));
            return startup;
        }
        StartupDecision::Normal { auto_disabled, warned_once: _ } => {
            startup.auto_disabled = auto_disabled;
        }
    }
    if force_safe_mode {
        startup.safe_mode = true;
        return startup;
    }

    let mut search_dirs = vec![config_home.join("acanthus").join("plugins")];
    if let Ok(data_dirs) = std::env::var("XDG_DATA_DIRS") {
        for dir in data_dirs.split(':').filter(|s| !s.is_empty()) {
            search_dirs.push(PathBuf::from(dir).join("acanthus").join("plugins"));
        }
    }
    let enabled: Vec<_> = discover_plugins(&search_dirs, &disabled).into_iter().filter(|p| p.enabled).collect();
    if enabled.is_empty() {
        return startup;
    }
    let manifests: Vec<PluginManifest> = enabled.iter().map(|p| p.manifest.clone()).collect();
    let order = match resolve_load_order(&manifests) {
        Ok(order) => order,
        Err(err) => {
            startup.errors.push(("*".to_owned(), err.to_string()));
            return startup;
        }
    };
    let host_id = BuildId::current();
    let mut loader = PluginLoader::new();
    for idx in order {
        let plugin = &enabled[idx];
        startup.ordered.push(plugin.manifest.name.clone());
        if !plugin.library.is_file() {
            startup
                .errors
                .push((plugin.manifest.name.clone(), format!("missing library {}", plugin.library.display())));
            continue;
        }
        let mut registrar = PluginRegistrar::new(&plugin.manifest.name, builtins.iter().cloned());
        match loader.load_library(&plugin.library, &host_id, &mut registrar, false) {
            Ok(()) => startup.loaded.push(plugin.manifest.name.clone()),
            Err(err) => {
                startup.errors.push((plugin.manifest.name.clone(), err.to_string()));
            }
        }
    }
    startup
}

pub(crate) fn now_unix_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn value_to_json(value: &Value) -> JsonValue {
    match value {
        Value::Null => JsonValue::Null,
        Value::Bool(b) => json!(b),
        Value::Number(n) => json!(n),
        Value::Text(t) => json!(t),
        Value::Color(c) => json!(format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            (c.r * 255.0).round() as u8,
            (c.g * 255.0).round() as u8,
            (c.b * 255.0).round() as u8,
            (c.a * 255.0).round() as u8
        )),
        Value::List(items) => JsonValue::Array(items.iter().map(value_to_json).collect()),
    }
}

fn json_to_value(value: &JsonValue) -> Result<Value, String> {
    match value {
        JsonValue::Null => Ok(Value::Null),
        JsonValue::Bool(b) => Ok(Value::Bool(*b)),
        JsonValue::Number(n) => n.as_f64().map(Value::Number).ok_or_else(|| "number out of range".to_owned()),
        JsonValue::String(s) => {
            if let Some(hex) = s.strip_prefix('#')
                && matches!(hex.len(), 6 | 8)
                && let Ok(v) = u32::from_str_radix(hex, 16)
            {
                return Ok(Value::Color(if hex.len() == 6 { Color::hex(v) } else { Color::hexa(v) }));
            }
            Ok(Value::Text(s.clone()))
        }
        JsonValue::Array(arr) => arr.iter().map(json_to_value).collect::<Result<Vec<_>, _>>().map(Value::List),
        JsonValue::Object(_) => Err("objects are not ACN values".to_owned()),
    }
}

pub(crate) fn bind_host_ipc(
    ipc: &IpcRegistry,
    actions: &Rc<Actions>,
    hot: Rc<RefCell<Hot>>,
    stats: Rc<RefCell<Vec<FrameSample>>>,
) {
    actions.serve(ipc, "actions", "handleCommand");
    let methods_reg = ipc.clone();
    ipc.register("host", "methods", move |_| {
        let list: Vec<JsonValue> = methods_reg.methods().into_iter().map(|(t, m)| json!([t, m])).collect();
        Ok(JsonValue::Array(list))
    });
    let stats_ref = stats;
    ipc.register("host", "stats", move |_| {
        let items = stats_ref.borrow();
        serde_json::to_value(&*items).map_err(|e| e.to_string())
    });
    let reload_hot = hot.clone();
    ipc.register("host", "reload", move |_| {
        reload_hot.borrow().request_reload();
        Ok(json!("scheduled"))
    });
    let get_hot = hot.clone();
    ipc.register("host", "get_prop", move |args| {
        let borrowed = get_hot.borrow();
        let Some(built) = borrowed.built() else {
            return Err("no active scene".to_owned());
        };
        if args.is_empty() {
            let rows: Vec<JsonValue> =
                built.props().into_iter().map(|(id, prop, val)| json!([id, prop, value_to_json(&val)])).collect();
            return Ok(JsonValue::Array(rows));
        }
        let id = args.first().and_then(JsonValue::as_str).ok_or("get_prop needs id and prop")?;
        let prop = args.get(1).and_then(JsonValue::as_str).ok_or("get_prop needs id and prop")?;
        built.prop(id, prop).map(|v| value_to_json(&v)).ok_or_else(|| format!("unknown property `{id}.{prop}`"))
    });
    ipc.register("host", "set_prop", move |args| {
        let borrowed = hot.borrow();
        let Some(built) = borrowed.built() else {
            return Err("no active scene".to_owned());
        };
        let id = args.first().and_then(JsonValue::as_str).ok_or("set_prop needs id, prop and value")?;
        let prop = args.get(1).and_then(JsonValue::as_str).ok_or("set_prop needs id, prop and value")?;
        let raw = args.get(2).ok_or("set_prop needs id, prop and value")?;
        let val = json_to_value(raw)?;
        built.set_prop(id, prop, val)?;
        Ok(JsonValue::Null)
    });
}

pub(crate) fn host_functions(config: &Path, actions: &Rc<Actions>) -> Functions {
    let mut functions = Functions::standard();
    functions.register("log", 1..=1, |_| Ok(Value::Null));
    bind_actions(&mut functions, actions);
    if let Some(dir) = config.parent().map(|d| d.join("i18n")).filter(|d| d.is_dir()) {
        let lang = system_language(|k| std::env::var(k).ok());
        let i18n = I18n::new(&dir, &lang);
        bind_i18n(&mut functions, &i18n);
    } else {
        functions.register("t", 1..=1, |args| match args.first() {
            Some(Value::Text(key)) => Ok(Value::Text(key.clone())),
            Some(_) => Err("t expects a text key".to_owned()),
            None => Err("t expects one key".to_owned()),
        });
    }
    functions
}

pub(crate) fn run_window(
    path: PathBuf,
    title: &str,
    app_id: &str,
    size: (u32, u32),
    globals: Vec<String>,
    actions: Rc<Actions>,
    socket: Option<PathBuf>,
) -> Result<(), String> {
    let mut app = App::new().map_err(|e| e.to_string())?;
    let theme = Theme::new();
    let tokens = theme.tokens;
    let theme_for_colors = theme.clone();
    let registry = Rc::new(
        standard_registry()
            .with_colors(move |name| theme_for_colors.role(name))
            .with_scales(move |scale| tokens.scale(scale)),
    );
    let functions = host_functions(&path, &actions);
    let host_globals = Rc::new(HostGlobals::new(app.loop_handle(), theme, globals));
    let hot = Rc::new(RefCell::new(Hot::new(path, registry, Rc::new(functions), host_globals)));
    hot.borrow_mut().watch(&app.loop_handle()).map_err(|e| e.to_string())?;
    let stats = Rc::new(RefCell::new(Vec::<FrameSample>::new()));
    let _crash = socket.as_ref().map(|sock| {
        let report_dir = sock.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        let journal = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .unwrap_or_else(|| report_dir.clone())
            .join("acanthus")
            .join("crashes.json");
        install_crash_handler(report_dir, journal)
    });
    let _ipc = match socket {
        Some(sock) => {
            let ipc = IpcRegistry::new();
            bind_host_ipc(&ipc, &actions, hot.clone(), stats.clone());
            Some(IpcServer::bind(&app.loop_handle(), &sock, ipc).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    let mut config = WindowConfig::new(title);
    config.app_id = app_id.to_owned();
    config.size = size;
    let init_hot = hot.clone();
    let (surface, _) = app
        .window(config, |scene| {
            let root = scene.root();
            let _ = init_hot.borrow_mut().poll(scene, root);
        })
        .map_err(|e| e.to_string())?;
    app.on_update(move |state| {
        if let Some(scene) = state.scene_mut(surface) {
            let root = scene.root();
            let _ = hot.borrow_mut().poll(scene, root);
            let s = scene.stats().get_untracked();
            if s.primitives > 0 || s.layout > Duration::ZERO || s.display > Duration::ZERO {
                let layout_ms = s.layout.as_secs_f32() * 1000.0;
                let display_ms = s.display.as_secs_f32() * 1000.0;
                let mut buf = stats.borrow_mut();
                buf.push(FrameSample {
                    frame_ms: layout_ms + display_ms,
                    layout_ms,
                    display_ms,
                    primitives: s.primitives,
                });
                if buf.len() > 2048 {
                    let excess = buf.len() - 2048;
                    buf.drain(..excess);
                }
            }
        }
    });
    app.run().map_err(|e| e.to_string())
}

pub(crate) struct TargetFlags {
    pub pid: Option<u32>,
    pub name: Option<String>,
    pub rest: Vec<String>,
}

pub(crate) fn parse_target_flags(args: &[String]) -> Result<TargetFlags, String> {
    let (mut pid, mut name, mut rest) = (None, None, Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--pid" => {
                let raw = it.next().ok_or("--pid needs a number")?;
                pid = Some(raw.parse().map_err(|_| "--pid needs a number".to_owned())?);
            }
            "-n" | "--id" => {
                name = Some(it.next().ok_or(format!("{a} needs a name"))?.clone());
            }
            _ => rest.push(a.clone()),
        }
    }
    Ok(TargetFlags { pid, name, rest })
}

fn parse_cli_json(raw: &str) -> JsonValue {
    serde_json::from_str(raw).unwrap_or_else(|_| JsonValue::String(raw.to_owned()))
}

pub(crate) fn ipc_command(dir: &Path, args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let TargetFlags { pid, name, rest } = parse_target_flags(args)?;
    let (sub, tail) = rest.split_first().ok_or("ipc takes show, call or prop")?;
    let instance = resolve_instance(dir, pid, name.as_deref())?;
    let sock = instance.socket.ok_or_else(|| format!("instance {} has no ipc socket", instance.pid))?;
    match sub.as_str() {
        "show" => {
            if !tail.is_empty() {
                return Err("ipc show takes no positional arguments".into());
            }
            let reply = IpcClient::call(&sock, "host", "methods", &[]).map_err(|e| e.to_string())?;
            if let Some(items) = reply.as_array() {
                for item in items {
                    if let (Some(t), Some(m)) =
                        (item.get(0).and_then(JsonValue::as_str), item.get(1).and_then(JsonValue::as_str))
                    {
                        let _ = writeln!(out, "{t}.{m}");
                    }
                }
            }
            Ok(0)
        }
        "call" => {
            let [target, method, extra @ ..] = tail else {
                return Err("ipc call takes TARGET METHOD [ARG...]".into());
            };
            let call_args: Vec<JsonValue> = extra.iter().map(|a| parse_cli_json(a)).collect();
            let reply = IpcClient::call(&sock, target, method, &call_args).map_err(|e| e.to_string())?;
            if !reply.is_null() {
                let _ = writeln!(out, "{reply}");
            }
            Ok(0)
        }
        "prop" => match tail {
            [] => {
                let reply = IpcClient::call(&sock, "host", "get_prop", &[]).map_err(|e| e.to_string())?;
                if let Some(items) = reply.as_array() {
                    for row in items {
                        if let (Some(id), Some(prop), Some(val)) =
                            (row.get(0).and_then(JsonValue::as_str), row.get(1).and_then(JsonValue::as_str), row.get(2))
                        {
                            let _ = writeln!(out, "{id}.{prop} = {val}");
                        }
                    }
                }
                Ok(0)
            }
            [spec] => {
                let (id, prop) = spec.split_once('.').ok_or("prop expects ID.PROP")?;
                let reply =
                    IpcClient::call(&sock, "host", "get_prop", &[json!(id), json!(prop)]).map_err(|e| e.to_string())?;
                let _ = writeln!(out, "{reply}");
                Ok(0)
            }
            [spec, value] => {
                let (id, prop) = spec.split_once('.').ok_or("prop expects ID.PROP")?;
                IpcClient::call(&sock, "host", "set_prop", &[json!(id), json!(prop), parse_cli_json(value)])
                    .map_err(|e| e.to_string())?;
                Ok(0)
            }
            _ => Err("ipc prop takes [ID.PROP [VALUE]]".into()),
        },
        other => Err(format!("unknown ipc subcommand `{other}`, use show, call or prop")),
    }
}

pub(crate) fn list_command(dir: &Path, out: &mut dyn Write) {
    for instance in list(dir) {
        let _ = writeln!(out, "{}\t{}\t{}", instance.pid, instance.name, instance.config.display());
    }
}

pub(crate) fn kill_command(dir: &Path, args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let (flag, value) = match args {
        [flag, value] if flag == "--pid" || flag == "-n" => (flag.as_str(), value.as_str()),
        _ => return Err("kill takes --pid PID or -n NAME".into()),
    };
    let matching: Vec<Instance> = list(dir)
        .into_iter()
        .filter(|i| if flag == "--pid" { i.pid.to_string() == value } else { i.name == value })
        .collect();
    if matching.is_empty() {
        return Err(format!("no running instance matches {value}"));
    }
    for instance in matching {
        let pid = i32::try_from(instance.pid).ok().and_then(Pid::from_raw).ok_or("bad pid")?;
        kill_process(pid, Signal::TERM).map_err(|e| format!("cannot stop {}: {e}", instance.pid))?;
        let _ = writeln!(out, "stopped {} {}", instance.pid, instance.name);
    }
    Ok(0)
}

pub(crate) fn reload_command(dir: &Path, args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let TargetFlags { pid, name, rest } = parse_target_flags(args)?;
    if !rest.is_empty() {
        return Err("reload takes only --pid PID or -n NAME".into());
    }
    let instance = resolve_instance(dir, pid, name.as_deref())?;
    let sock = instance.socket.ok_or_else(|| format!("instance {} has no ipc socket", instance.pid))?;
    IpcClient::call(&sock, "host", "reload", &[]).map_err(|e| e.to_string())?;
    let _ = writeln!(out, "reloaded {} {}", instance.pid, instance.name);
    Ok(0)
}

pub(crate) fn report_command(dir: &Path, args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let TargetFlags { pid, name, rest } = parse_target_flags(args)?;
    let mut duration_secs: u64 = 30;
    let mut output_path: Option<PathBuf> = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--duration" => {
                let raw = it.next().ok_or("--duration needs seconds")?;
                duration_secs = raw.parse().map_err(|_| "--duration needs seconds".to_owned())?;
            }
            "--output" | "-o" => {
                let raw = it.next().ok_or(format!("{a} needs a file path"))?;
                output_path = Some(PathBuf::from(raw));
            }
            _ => return Err(format!("unknown flag `{a}` for report")),
        }
    }
    let mut samples: Vec<FrameSample> = Vec::new();
    if let Ok(instance) = resolve_instance(dir, pid, name.as_deref())
        && let Some(sock) = instance.socket
    {
        let start = Instant::now();
        let target = Duration::from_secs(duration_secs);
        loop {
            if let Ok(reply) = IpcClient::call(&sock, "host", "stats", &[])
                && let Ok(batch) = serde_json::from_value::<Vec<FrameSample>>(reply)
            {
                samples = batch;
            }
            if start.elapsed() >= target {
                break;
            }
            std::thread::sleep(Duration::from_millis(250).min(target.saturating_sub(start.elapsed())));
        }
    }
    let report = PerfReport {
        duration_secs,
        budget_ms: 16.67,
        frames: FrameSummary::from_samples(&samples, 16.67),
        system: SystemSnapshot::collect(None),
    };
    let md = report.to_markdown();
    match output_path {
        Some(path) => std::fs::write(&path, md).map_err(|e| format!("{}: {e}", path.display()))?,
        None => {
            let _ = write!(out, "{md}");
        }
    }
    Ok(0)
}

pub(crate) fn log_command(dir: &Path, args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let TargetFlags { pid, name, rest } = parse_target_flags(args)?;
    let mut limit: Option<usize> = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--lines" => {
                let raw = it.next().ok_or("--lines needs a number")?;
                limit = Some(raw.parse().map_err(|_| "--lines needs a number".to_owned())?);
            }
            _ => return Err(format!("unknown flag `{a}` for log")),
        }
    }
    let instance = resolve_instance(dir, pid, name.as_deref())?;
    let log = instance.log.ok_or_else(|| format!("instance {} has no log file", instance.pid))?;
    let text = std::fs::read_to_string(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    match limit {
        Some(n) => {
            let lines: Vec<&str> = text.lines().collect();
            let start = lines.len().saturating_sub(n);
            for line in &lines[start..] {
                let _ = writeln!(out, "{line}");
            }
        }
        None => {
            let _ = write!(out, "{text}");
        }
    }
    Ok(0)
}

const BACKOFF_INITIAL: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
const HEALTHY_WINDOW: Duration = Duration::from_secs(60);

pub(crate) fn supervise_loop(
    mut run_once: impl FnMut() -> Result<(i32, Duration), String>,
    mut sleep: impl FnMut(Duration),
) -> Result<i32, String> {
    let mut delay = BACKOFF_INITIAL;
    loop {
        let (code, elapsed) = run_once()?;
        if code == 0 {
            return Ok(0);
        }
        if elapsed >= HEALTHY_WINDOW {
            delay = BACKOFF_INITIAL;
        }
        sleep(delay);
        delay = (delay * 2).min(BACKOFF_MAX);
    }
}

pub(crate) fn strip_run_flags(args: &[String], drop_supervise: bool) -> Vec<String> {
    args.iter().filter(|a| a.as_str() != "-d" && (!drop_supervise || a.as_str() != "--supervise")).cloned().collect()
}

pub(crate) fn daemonize(args: &[String]) -> Result<i32, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate binary: {e}"))?;
    let mut child_args = vec!["run".to_owned(), "--supervise".to_owned()];
    child_args.extend(strip_run_flags(args, true));
    std::process::Command::new(exe)
        .args(child_args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start background host: {e}"))?;
    Ok(0)
}

pub(crate) fn supervise_process(args: &[String]) -> Result<i32, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate binary: {e}"))?;
    let mut child_args = vec!["run".to_owned()];
    child_args.extend(strip_run_flags(args, true));
    supervise_loop(
        || {
            let started = Instant::now();
            let status = std::process::Command::new(&exe)
                .args(&child_args)
                .status()
                .map_err(|e| format!("cannot spawn host: {e}"))?;
            Ok((status.code().unwrap_or(1), started.elapsed()))
        },
        std::thread::sleep,
    )
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use acanthus_scene::{Fonts, Scene};
    use calloop::EventLoop;

    use super::*;

    fn register(dir: &Path, instance: &Instance) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let mut text = format!("name={}\nconfig={}\n", instance.name, instance.config.display());
        if let Some(sock) = &instance.socket {
            text.push_str(&format!("socket={}\n", sock.display()));
        }
        if let Some(log) = &instance.log {
            text.push_str(&format!("log={}\n", log.display()));
        }
        std::fs::write(dir.join(instance.pid.to_string()), text)
    }

    fn unregister(dir: &Path, pid: u32) {
        let _ = std::fs::remove_file(dir.join(pid.to_string()));
    }

    #[test]
    fn config_resolves_by_name_directory_and_file() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("acanthus").join("bar");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("shell.acn"), "acn 0\n").unwrap();
        assert_eq!(resolve_config(home.path(), Some("bar")).unwrap(), dir.join("shell.acn"));
        assert_eq!(resolve_config(home.path(), Some(dir.to_str().unwrap())).unwrap(), dir.join("shell.acn"));
        assert_eq!(
            resolve_config(home.path(), Some(dir.join("shell.acn").to_str().unwrap())).unwrap(),
            dir.join("shell.acn")
        );
        assert!(resolve_config(home.path(), None).unwrap_err().contains("default"));
    }

    #[test]
    fn the_registry_lists_live_instances_drops_dead_ones_and_kills_by_pid() {
        let dir = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id();
        let live = Instance { pid, name: "bar".into(), config: "/c/shell.acn".into(), socket: None, log: None };
        register(dir.path(), &live).unwrap();
        register(
            dir.path(),
            &Instance { pid: 4_000_000, name: "gone".into(), config: "/x".into(), socket: None, log: None },
        )
        .unwrap();
        assert_eq!(list(dir.path()), vec![live]);
        assert!(!dir.path().join("4000000").exists());
        let mut out = Vec::new();
        assert!(kill_command(dir.path(), &["-n".into(), "nobody".into()], &mut out).is_err());
        kill_command(dir.path(), &["--pid".into(), pid.to_string()], &mut out).unwrap();
        child.wait().unwrap();
        assert!(list(dir.path()).is_empty());
        unregister(dir.path(), pid);
    }

    #[test]
    fn registration_adds_the_current_process_and_cleans_up_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let path = PathBuf::from("/cfg/shell.acn");
        let guard = Registration::create(dir.path(), "panel", &path).unwrap();
        let entries = list(dir.path());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].pid, std::process::id());
        assert_eq!(entries[0].name, "panel");
        assert_eq!(entries[0].config, path);
        assert_eq!(entries[0].socket.as_deref(), Some(guard.socket.as_path()));
        assert_eq!(entries[0].log.as_deref(), Some(guard.log.as_path()));
        drop(guard);
        assert!(list(dir.path()).is_empty());
    }

    #[test]
    fn run_args_parse_flags_and_reject_unknown_ones() {
        let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let parsed = parse_run_args(&args(&[
            "-c",
            "bar",
            "-n",
            "top",
            "--size",
            "800x40",
            "--reduced-motion",
            "-d",
            "--supervise",
            "--safe-mode",
        ]))
        .unwrap();
        assert_eq!(
            parsed,
            RunArgs {
                spec: Some("bar".into()),
                name: Some("top".into()),
                size: (800, 40),
                reduced_motion: true,
                daemon: true,
                supervise: true,
                safe_mode: true,
            }
        );
        assert!(parse_run_args(&args(&["--unknown"])).is_err());
        assert!(parse_run_args(&args(&["--size", "bad"])).is_err());
    }

    #[test]
    fn ipc_show_call_and_prop_round_trip_against_a_live_host_socket() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("shell.acn");
        std::fs::write(&cfg, "acn 0\nSlider { id: vol\n width: 120\n value: 0.25 }\n").unwrap();
        let guard = Registration::create(dir.path(), "shell", &cfg).unwrap();
        let theme = Theme::new();
        let registry = Rc::new(standard_registry().with_colors(move |r| theme.role(r)));
        let actions = Actions::new("popup");
        let calls = Rc::new(RefCell::new(Vec::new()));
        let sink = calls.clone();
        actions.register(&["ping"], None, move |v, e| sink.borrow_mut().push(format!("{}:{e}", v.word())), || {});
        let hot = Rc::new(RefCell::new(Hot::new(
            cfg.clone(),
            registry,
            Rc::new(Functions::standard()),
            Rc::new(Declared(Vec::new())),
        )));
        let mut scene = Scene::new(Fonts::new());
        let root = scene.root();
        hot.borrow_mut().reload(&mut scene, root).unwrap();

        let mut event_loop: EventLoop<'static, ()> = EventLoop::try_new().unwrap();
        let ipc = IpcRegistry::new();
        let stats =
            Rc::new(RefCell::new(vec![FrameSample { frame_ms: 4.5, layout_ms: 1.5, display_ms: 3.0, primitives: 16 }]));
        bind_host_ipc(&ipc, &actions, hot.clone(), stats);
        let _server = IpcServer::bind(&event_loop.handle(), &guard.socket, ipc).unwrap();

        let run_cli = |event_loop: &mut EventLoop<'static, ()>, cli_args: &[&str]| -> String {
            let dir_path = dir.path().to_path_buf();
            let owned: Vec<String> = cli_args.iter().map(|s| (*s).to_owned()).collect();
            let worker = std::thread::spawn(move || {
                let mut out = Vec::new();
                let code = ipc_command(&dir_path, &owned, &mut out).unwrap();
                assert_eq!(code, 0);
                String::from_utf8(out).unwrap()
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            while !worker.is_finished() && Instant::now() < deadline {
                event_loop.dispatch(Duration::from_millis(10), &mut ()).unwrap();
            }
            worker.join().unwrap()
        };

        let shown = run_cli(&mut event_loop, &["show"]);
        assert!(shown.contains("actions.handleCommand") && shown.contains("host.reload"), "{shown}");

        run_cli(&mut event_loop, &["call", "actions", "handleCommand", "open", "ping", "hi"]);
        assert_eq!(*calls.borrow(), vec!["open:hi".to_owned()]);

        let before = run_cli(&mut event_loop, &["prop", "vol.value"]);
        assert_eq!(before.trim(), "0.25");

        run_cli(&mut event_loop, &["prop", "vol.value", "0.75"]);
        let after = run_cli(&mut event_loop, &["prop", "vol.value"]);
        assert_eq!(after.trim(), "0.75");

        let dir_path = dir.path().to_path_buf();
        let worker = std::thread::spawn(move || {
            let mut out = Vec::new();
            assert_eq!(reload_command(&dir_path, &[], &mut out).unwrap(), 0);
            String::from_utf8(out).unwrap()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !worker.is_finished() && Instant::now() < deadline {
            event_loop.dispatch(Duration::from_millis(10), &mut ()).unwrap();
        }
        assert!(worker.join().unwrap().contains("reloaded"));
        assert!(hot.borrow_mut().poll(&mut scene, root).unwrap().is_ok());

        let dir_path = dir.path().to_path_buf();
        let worker = std::thread::spawn(move || {
            let mut out = Vec::new();
            let args = vec!["--duration".to_owned(), "0".to_owned()];
            assert_eq!(report_command(&dir_path, &args, &mut out).unwrap(), 0);
            String::from_utf8(out).unwrap()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !worker.is_finished() && Instant::now() < deadline {
            event_loop.dispatch(Duration::from_millis(10), &mut ()).unwrap();
        }
        let report_md = worker.join().unwrap();
        assert!(report_md.contains("# Acanthus performance report"));
        assert!(report_md.contains("| Samples | 1 |"));
    }

    #[test]
    fn log_command_reads_full_and_tailed_lines() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("shell.acn");
        std::fs::write(&cfg, "acn 0\nItem {}\n").unwrap();
        let guard = Registration::create(dir.path(), "panel", &cfg).unwrap();
        std::fs::write(&guard.log, "first\nsecond\nthird\n").unwrap();
        let mut full = Vec::new();
        assert_eq!(log_command(dir.path(), &["-n".into(), "panel".into()], &mut full).unwrap(), 0);
        assert_eq!(String::from_utf8(full).unwrap(), "first\nsecond\nthird\n");
        let mut tail = Vec::new();
        assert_eq!(log_command(dir.path(), &["--lines".into(), "2".into()], &mut tail).unwrap(), 0);
        assert_eq!(String::from_utf8(tail).unwrap(), "second\nthird\n");
    }

    #[test]
    fn supervisor_doubles_backoff_caps_at_thirty_resets_after_healthy_run_and_stops_on_zero() {
        let mut runs = vec![
            (1, Duration::from_secs(2)),
            (1, Duration::from_secs(2)),
            (1, Duration::from_secs(2)),
            (1, Duration::from_secs(2)),
            (1, Duration::from_secs(2)),
            (1, Duration::from_secs(2)),
            (1, Duration::from_secs(65)),
            (0, Duration::from_secs(10)),
        ]
        .into_iter();
        let mut sleeps = Vec::new();
        let code = supervise_loop(|| Ok(runs.next().unwrap()), |d| sleeps.push(d.as_secs())).unwrap();
        assert_eq!(code, 0);
        assert_eq!(sleeps, vec![1, 2, 4, 8, 16, 30, 1]);
    }

    #[test]
    fn host_functions_wire_actions_and_neighbouring_i18n_directory() {
        let dir = tempfile::tempdir().unwrap();
        let i18n_dir = dir.path().join("i18n");
        std::fs::create_dir_all(&i18n_dir).unwrap();
        std::fs::write(i18n_dir.join("en.json"), r#"{"title":"Shell"}"#).unwrap();
        let cfg = dir.path().join("shell.acn");
        std::fs::write(&cfg, "acn 0\nText { text: t(\"title\") }\n").unwrap();
        let actions = Actions::new("popup");
        actions.register(&["menu"], None, |_, _| {}, || {});
        let functions = host_functions(&cfg, &actions);
        let scope = Declared(Vec::new());
        let val = acanthus_markup::Expr::parse("t(\"title\")").unwrap().eval(&scope, &functions).unwrap();
        assert_eq!(val, Value::Text("Shell".into()));
        assert!(acanthus_markup::Expr::parse("action(\"menu\")").unwrap().check(&scope, &functions).is_empty());
        assert!(!acanthus_markup::Expr::parse("t(\"missing\")").unwrap().check(&scope, &functions).is_empty());
    }

    #[test]
    fn host_plugin_loader_honours_safe_mode_two_strikes_and_dependency_order() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("cfg");
        let state = tmp.path().join("state");
        let plugins_root = cfg.join("acanthus/plugins");
        let base_dir = plugins_root.join("base-plug");
        let app_dir = plugins_root.join("app-plug");
        let bad_dir = plugins_root.join("crashy");
        std::fs::create_dir_all(&base_dir).unwrap();
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&bad_dir).unwrap();
        std::fs::write(base_dir.join("plugin.toml"), "name = \"base-plug\"\nversion = \"1.0\"\n").unwrap();
        std::fs::write(
            app_dir.join("plugin.toml"),
            "name = \"app-plug\"\nversion = \"1.0\"\nrequires = [\"base-plug\"]\n",
        )
        .unwrap();
        std::fs::write(bad_dir.join("plugin.toml"), "name = \"crashy\"\nversion = \"1.0\"\n").unwrap();

        let builtins = vec!["Text".to_owned()];
        let forced = load_host_plugins(&cfg, &state, true, &builtins, 10_000);
        assert!(forced.safe_mode);
        assert!(forced.ordered.is_empty());

        let mut journal = CrashJournal::load(state.join("acanthus/crashes.json"));
        for ts in [9_900, 9_950] {
            journal
                .record(acanthus_app::CrashRecord {
                    timestamp_secs: ts,
                    blamed_plugin: Some("crashy".into()),
                    reason: "panic".into(),
                    report_path: String::new(),
                })
                .unwrap();
        }
        let normal = load_host_plugins(&cfg, &state, false, &builtins, 10_000);
        assert!(!normal.safe_mode);
        assert_eq!(normal.auto_disabled, vec!["crashy".to_owned()]);
        assert_eq!(normal.ordered, vec!["base-plug".to_owned(), "app-plug".to_owned()]);
        assert_eq!(normal.errors.len(), 2);

        journal
            .record(acanthus_app::CrashRecord {
                timestamp_secs: 9_990,
                blamed_plugin: None,
                reason: "sigsegv".into(),
                report_path: String::new(),
            })
            .unwrap();
        let auto_safe = load_host_plugins(&cfg, &state, false, &builtins, 10_000);
        assert!(auto_safe.safe_mode);
        assert!(auto_safe.ordered.is_empty());
    }
}
