# ACN language stability policy

This policy governs the `.acn` markup language (`acanthus-markup`), its standard functions, and the component names and prop contracts exposed by `acanthus-widgets::standard_registry()`.

## Syntax versions

- Every `.acn` file may start with `acn N`, where `N` is a non-negative whole number. A file without a header is read as the current version (`acn 0`).
- A reader always rejects a file declaring a newer version than it supports, with a located diagnostic naming both versions.
- While the language is at `acn 0`, syntax and standard component contracts may evolve before engine `v1.0.0`, with every change recorded in `CHANGELOG.md` and `docs/acn-spec.md`.
- Once engine `v1.0.0` ships `acn 1`, every later `1.x` release remains strictly backwards-compatible with valid `acn 1` files. Breaking syntax changes require bumping the language header to `acn 2` while keeping the `acn 1` reader working for at least one major engine cycle.

## Additive versus breaking changes

- **Non-breaking (allowed within a syntax version):** adding a new standard component, adding an optional prop with a default or theme token, adding a built-in function to the whitelist, adding a new easing name, or relaxing a compile-time restriction (for example allowing reactive expressions where only constants used to be accepted).
- **Breaking (requires a new syntax version after `v1.0.0`):** removing or renaming a component, prop, event or built-in function; changing a prop's kind; making an optional prop required; changing operator precedence, truthiness or `+` semantics; changing how `Repeater` scopes `index` or renames `id`.

## Deprecation

- Deprecated components, props, easing names and functions remain accepted for at least one full minor engine release cycle after deprecation is announced in `CHANGELOG.md`.
- While deprecated, the compiler and `acanthus check` continue to build the file without failing and emit a warning naming the replacement.
- A deprecated construct is removed only in a release whose changelog marks the removal `breaking:` and bumps the syntax version when required.

## Compatibility guarantees and testing

- Every released syntax version has an automated compatibility suite (`crates/acanthus-markup/tests/compat_v0.rs` for `acn 0`) exercised by `scripts/check.sh`.
- The suite locks version header handling, future-version rejection, every documented lexical and expression construct, built-in function names and arities, `Behavior` motions, `Repeater` expansion, and core component prop kinds so regressions fail CI immediately.
