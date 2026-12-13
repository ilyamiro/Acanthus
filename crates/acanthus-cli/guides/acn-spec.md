# ACN syntax specification, version 0

ACN is the declarative markup language of Acanthus. A `.acn` file describes a tree of components and compiles directly to the same `Component` builder calls and reactive `Effect` bindings as the Rust API. The syntax stays close to QML so porting is mechanical. There is no scripting: values are expressions of a small typed language with a whitelisted function table.

The version of a file is its first statement, `acn 0`. A file without it is read as version 0. A reader rejects a newer version with a located error. Stability and deprecation rules are defined in `acn-stability`.

## Lexical rules

- UTF-8 text. Line comments `// ...` and block comments `/* ... */` (not nested) are whitespace.
- Identifiers: `[A-Za-z_][A-Za-z0-9_]*`. A component name starts with an upper-case letter; properties, ids and functions are `snake_case` and start with a lower-case letter or `_`.
- Numbers: `12`, `0.5`, `.5`, `1e3`. All numbers are `f64` in the language.
- Strings: `"..."` with the escapes `\" \\ \n \t \u{hex}`. A string may not contain a raw newline.
- Colours: `#rgb`, `#rrggbb`, `#rrggbbaa`.
- Keywords: `acn`, `id`, `property`, `Behavior`, `on`, `true`, `false`, `null`.
- Punctuation: `{ } ( ) [ ] : ; , . ? ! + - * / % < > <= >= == != && ||`.
- Members of a component are separated by a newline or `;`. A line that starts with a binary operator, `(`, `[` or `.` continues the previous expression only inside parentheses or brackets.

## Grammar

```
file      = [ "acn" number ] component
component = Name "{" { member } "}"
member    = "id" ":" ident
          | "property" ident ":" expr
          | "on_" ident ":" expr
          | "Behavior" "on" ident "{" component "}"
          | ident ":" expr
          | component
```

- `id: name` gives the component a name that expressions can use as a path root (`name.prop`).
- `property name: expr` declares a reactive value that any expression in the file reads by its bare name; names are unique per file.
- `on_event: expr` binds an event matching the component's event prop (`on_click`, `on_drag`, `on_toggle`, `on_moved`, `on_select`, `on_change`, `on_close`); the expression is evaluated when the event fires and is normally a call (`on_click: action("popup")`). Handlers carrying an event payload (number, bool, text or index) read it as `value`.
- `Behavior on prop { Tween { duration: 200; easing: "OutCubic" } }` and `Behavior on prop { Spring { spring: 3.0; damping: 0.25; mass: 1.0 } }` animate changes of `prop` (mapping to `Node::animate` on `x`, `y`, `width`, `height`, `opacity`, `scale`, `rotation`, `color`, `radius`, `border_width`, and `border_color`). Easing names match Qt (`Linear`, `InOutQuad`, `OutCubic`, `OutQuint`, `OutBack`, etc.) with did-you-mean diagnostics on typos.
- `Repeater { count: expr  Child { ... } }` supports both static and dynamic repetition:
  - Constant integer counts (`0..=1000`, which may reference an outer `index`) expand at compile time; inside each copy `index` is the 0-based copy number, and an `id: item` becomes `item_N` from outside while remaining `item` inside the copy.
  - Reactive integer or list expressions mount dynamically through `Scene::repeater`, creating and cleaning up copies automatically as the signal changes.
- Multi-slot containers (`Component::slots`) route child `i` into slot `i` (`Tabs` puts child `i` in panel `i`; `Dialog` puts children in its body column; `PopupFrame` mounts children inside its morphing card). Text-list props (`labels: ["A", "B"]`) fix their slot count on first evaluation.
- Any other `name: expr` sets a property of the component. Expressions re-evaluate reactively whenever a signal they read changes. Unspecified themed colours and scaled spacing/radius props take their defaults from `Theme` and `Tokens`.

## Standard components

The standard widget registry (`acanthus_widgets::standard_registry()`) provides 31 components:

- Scene primitives: `Item`, `Rect`, `Text`, `Column`, `Row`.
- Controls and containers: `Chart`, `Checkbox`, `Dialog`, `Dropdown`, `FluidWave`, `IconButton`, `Marquee`, `Menu`, `NumberSelector`, `PopupFrame`, `ProgressBar`, `RadioGroup`, `ScrollBar`, `SearchField`, `Slider`, `Sparkline`, `Spinner`, `Switch`, `Tabs`, `TextArea`, `TimeSelector`, `Toggle`, `Tooltip`, `Video`, `WallpaperBlur`, `WaveSeek`.

## Expressions and functions

Precedence from loosest to tightest: `? :`, `||`, `&&`, `== !=`, `< <= > >=`, `+ -`, `* / %`, unary `- !`, postfix call `f(a, b)`, index `a[i]` and path `a.b.c`. `+` joins two texts and adds two numbers; every other mix of types is an error. `&&` and `||` short-circuit.

Values: number, text, bool, colour, list and null. A path resolves against ids (`id.prop`), declared `property` names, then host globals (services, theme, state). Calls resolve against the function whitelist:

- Built-ins: `min`, `max`, `clamp`, `abs`, `round`, `floor`, `ceil`, `mix`, `len`, `fmt_time`.
- Standard host bindings: `t(key)` (`bind_i18n`, literal keys verified against the loaded language catalogue at compile time) and `action(command, target?, extra?)` (`bind_actions`, literal names verified against registered actions and verbs at compile time).

## Diagnostics and recovery

`parse_all` recovers across invalid members to report multiple syntax errors in source order. Every syntax, name, type, arity, and literal-argument error includes `file:line:col`, a message, a caret underline, and the nearest known symbol (`did you mean \`color\`?`) when a name is misspelt.
