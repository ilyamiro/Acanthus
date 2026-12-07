# Markup (`.acn`) and the `acanthus` CLI host

Acanthus uses a hybrid authoring model: the Rust builder API is the stable core, and `.acn` markup compiles directly to the same `Component` calls and reactive `Effect` bindings.

## Language overview

Every `.acn` file starts with an optional version header (`acn 0`) followed by a root component tree:

```acn
acn 0
PopupFrame {
    id: card
    open: state.open
    width: 320
    height: 180
    Column {
        left: 16
        top: 16
        spacing: 10
        Text {
            id: heading
            text: t("panel.volume")
            font_size: 15
            font_weight: 600
        }
        Slider {
            id: volume
            width: 280
            value: audio.volume
            on_moved: action("volume.set")
        }
    }
}
```

### Key features

- **No scripting.** Expressions are pure and strongly typed (numbers, text, bool, `#rgb`/`#rrggbb`/`#rrggbbaa` colours, lists, null) with a whitelisted function table (`min`, `max`, `clamp`, `abs`, `round`, `floor`, `ceil`, `mix`, `len`, `fmt_time`, plus host-bound `t(key)` and `action(command, target?, extra?)`).
- **Compile-time validation.** `parse_all` recovers across bad members to report multiple syntax errors at once. Every component name, property name, type, path root, function call, literal translation key (`bind_i18n`), and literal action name (`bind_actions`) is validated before touching the `Scene`, producing `file:line:col` caret diagnostics with did-you-mean suggestions.
- **`Behavior on prop`.** `Behavior on opacity { Tween { duration: 200; easing: "OutCubic" } }` and `Behavior on x { Spring { spring: 3.0; damping: 0.25 } }` compile to `Node::animate`.
- **Static and reactive `Repeater`.**
  - Constant counts (`Repeater { count: 7  Child { ... } }`) expand at compile time; `index` is `0..N-1` and inner ids become `name_N`.
  - Reactive counts or list expressions (`Repeater { count: items.list  Child { ... } }`) mount dynamically through `Scene::repeater`, adding and cleaning up copies as signals change.
- **Compatibility.** Version stability rules are documented in `acanthus docs acn-stability` and locked by `crates/acanthus-markup/tests/compat_v0.rs`.

## Hot reload (`acanthus_markup::Hot`)

`Hot` watches `.acn` files through `acanthus_io::Watch` and reloads safely on save:

1. **Last good tree preserved.** The new file is parsed and compiled in full before removing the old subtree. On any syntax or compile error, the previous UI remains live and a high-z (`z: 10000`) red error band displaying `file:line:col: message` appears at the bottom until the next valid save.
2. **Live state survival.** `Built::carry_state_to` preserves live prop values on components keeping the same `id` across reloads unless the edited markup itself changed that property.
3. **In-flight animation survival.** Running `Behavior` animations on same-id nodes continue seamlessly from their current mid-flight value (`Node::animate_from` / `Animated::new_from`) instead of snapping.

## The `acanthus` CLI and host

`acanthus-cli` ships the `acanthus` command-line tool and runtime host:

| Command | Purpose |
|---|---|
| `acanthus check [--global NAME]... FILE...` | Parse and compile `.acn` files against `standard_registry()`, printing caret diagnostics (exit 1 on errors). |
| `acanthus fmt [--check] FILE...` | Idempotent 4-space formatter preserving strings and comments. |
| `acanthus new FILE` | Write a starter `.acn` file. |
| `acanthus preview [--size WxH] [--reduced-motion] [--global NAME]... FILE` | Open a `.acn` file in a toplevel window with live hot reload. |
| `acanthus run [-c NAME \| -p PATH] [-n NAME] [-d] [--supervise] [--safe-mode] [--size WxH] [--reduced-motion]` | Run a configuration (`<config>/acanthus/<name>/shell.acn`) with live reload, neighbouring `i18n/`, native plugins, IPC socket, crash handler, and optional daemon/supervisor backoff. |
| `acanthus shot [--size WxH] [--scale S] [--script STEPS] [--time MS] [--reduced-motion] FILE OUT.png` | Render a `.acn` file offscreen to PNG via `Headless`. |
| `acanthus where [NAME\|DIR\|FILE]` | Print the resolved configuration file path. |
| `acanthus list` / `acanthus kill --pid PID \| -n NAME` | List or stop registered running instances in `$XDG_RUNTIME_DIR/acanthus/`. |
| `acanthus ipc show\|call\|prop` | Inspect IPC methods, invoke `actions.handleCommand` or custom targets, and read/write live `id.prop` values. |
| `acanthus reload` / `acanthus log [--lines N]` | Trigger a hot reload over IPC or tail an instance's log file. |
| `acanthus report [--duration SECS] [--output FILE]` | Collect a sanitised Markdown performance report from `host.stats` IPC and system counters. |
| `acanthus plugin list\|info\|enable\|disable\|build` | Inspect, toggle, or compile native plugins. |
| `acanthus lsp [--global NAME]...` | Run the stdio JSON-RPC 2.0 language server (diagnostics, completion, hover, definition, references, rename). |
| `acanthus grammar vim\|textmate\|tree-sitter\|tree-sitter-highlights` | Emit editor grammars and highlight queries generated directly from the widget registry. |
| `acanthus complete FILE LINE COLUMN` | Return registry-backed completions at a cursor position. |
| `acanthus docs [TOPIC]` | Print offline versioned specs (`acn-spec`, `acn-stability`, `versioning`). |
| `acanthus --version` | Print engine version and `ACANTHUS_DISTRIBUTOR`. |
