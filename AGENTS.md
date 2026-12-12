# Acanthus

Standalone Rust Wayland toolkit and shell engine (progress: **96.5 %** toward engine v1; 1005 workspace tests + `--plugins` passing).

## Rules

- Run `cargo` only through `nix-shell --run '...'`.
- Verify before committing with `scripts/check.sh` (and `scripts/check.sh --plugins` when touching plugin or facade crates).
- No explanatory comments (`//`, `/* */`, WGSL comments) in code. Rustdoc (`///`, `//!`) is required on every public item (`#![deny(missing_docs)]` on all engine crates).
- No application names, hard-coded paths, or legacy `QS_` prefixes in engine crates, examples, or docs (except `docs/migration-from-quickshell.md`).
- Commit with a conventional one-line prefix and no AI attribution or `Co-Authored-By` lines.
- Guides live in `docs/engine/`; public API snapshots live in `docs/api/` (`cargo xtask api [--check]`).
