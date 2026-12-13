# Acanthus

Standalone Rust Wayland toolkit and shell engine (`v1.0.0` released; **98.2 %** toward engine v1 including live compositor visual sign-offs; 1020 workspace tests + `--plugins` passing).

## Rules

- Run `cargo` only through `nix-shell --run '...'`.
- Verify before committing with `scripts/check.sh` (and `scripts/check.sh --plugins` when touching plugin or facade crates).
- No explanatory comments (`//`, `/* */`, WGSL comments) in code. Rustdoc (`///`, `//!`) is required on every public item (`#![deny(missing_docs)]` on all engine crates).
- No application names or hard-coded paths anywhere in engine crates, examples, or docs, and no legacy `QS_` prefixes (except `docs/migration-from-quickshell.md` when explaining migration from Quickshell).
- Commit with a conventional one-line prefix and no AI attribution or `Co-Authored-By` lines.
- Guides live in `docs/engine/`; public API snapshots live in `docs/api/` (`cargo xtask api [--check]`).
