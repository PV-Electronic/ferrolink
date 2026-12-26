# Contributing

- By contributing you agree that your contribution is licensed under the [MIT licence](LICENSE), and you confirm that you have the right to submit it.
- Do not copy code, artwork, icons or text from other products or projects unless its licence allows it; name the source and licence in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
- New dependencies must pass `cargo deny check`. New licences or advisory exceptions need the project owner's agreement.
- Coding and testing rules are below; setup is in [docs/ONBOARDING.md](docs/ONBOARDING.md). Planned tasks follow [docs/plan/01-workflow.md](docs/plan/01-workflow.md).
- Never commit credentials, keys, or real server names and addresses.

## Full releases

A full release (a `v*` tag without `-`) is done only when this is true and public:

- The build, the tag, the release and `version.json` name the same version, and the tag points at the tested commit.
- `docs/RELEASE-NOTES.md` has the section `## <version> ` for users; it becomes the release description.
- `README.md` shows the newest state, with `## What's new in <version>`, before the tag.
- After publishing: the release is latest and not a draft, its files are there and the README is on `main`.

Steps: [docs/RELEASING.md](docs/RELEASING.md).

## Toolchain and workspace

- Rust stable, pinned in `rust-toolchain.toml`. Edition 2021.
- Workspace layout:
  - `crates/ferrolink-core` — data model, settings resolution, store, .rdp files, display math
  - `crates/ferrolink-cli` — command-line parsing (mstsc + GNU style)
  - `crates/ferrolink-secrets` — credential storage
  - `crates/ferrolink-transport` — TCP, TLS, certificate pinning, proxies
  - `crates/ferrolink-session` — IronRDP session engine
  - `crates/ferrolink-ui` — egui screens and widgets
  - `apps/ferrolink` — the binary
  - 1.0 adds `crates/ferrolink-term`, `crates/ferrolink-import`, `crates/ferrolink-vault`
- **No implementer edits any `Cargo.toml` or `Cargo.lock`.** T-000 declares every dependency the plan uses in `[workspace.dependencies]`, T-001 (MVP) and C-1 (1.0) add them to each crate with `workspace = true`. If you need a dependency that is missing, set Status `blocked` and name it; the coordinator adds it and resumes you.
- Read `docs/notes/egui.md` (written by T-000) before writing egui or winit code: it records the exact API of the pinned versions.

## Code rules

- `#![forbid(unsafe_code)]` in every crate except `ferrolink-ui`, which uses `#![deny(unsafe_code)]` so that exactly two FFI modules, `session/grab/` (V-025) and `platform/macos.rs` (T-027), can `#![allow(unsafe_code)]`. No other file may allow it.
- Exception to "no blocking I/O on the UI thread": `Store` writes (small TOML files, lock held for milliseconds) may run on the UI thread. Network, keychain prompts and process waits may not.
- No `unwrap()` / `expect()` outside tests, except on a provably infallible operation with a comment `// infallible: <reason>`.
- Errors: library crates use `thiserror` enums; the binary uses `anyhow`. Error messages are lowercase, no trailing period.
- Logging: `tracing` only. Never log passwords, tokens, full credentials or clipboard contents. Types holding secrets implement `Debug` manually and print `"<redacted>"`.
- Secrets are `secrecy::SecretString`. Call `.expose_secret()` only at the point of use.
- Public items have a one-line doc comment. Modules have a `//!` header saying what they own.
- No blocking I/O on the UI thread. No `std::thread::sleep` in async code.
- Platform-specific code goes behind `#[cfg(target_os = "...")]` in a module named `platform/<os>.rs`.
- Keep functions under ~60 lines; split otherwise.
- Formatting: `cargo fmt`. Lints: `cargo clippy --all-targets -- -D warnings` must pass.

## Tests

- Every task lists required tests by name. Write them with exactly those names so the reviewer can find them.
- Unit tests live in the same file (`#[cfg(test)] mod tests`). Integration tests in `crates/<crate>/tests/`.
- Tests must not touch the real user config directory or the real OS keychain. Use `tempfile::tempdir()` and the in-memory secret store.
- Tests needing a live RDP server are marked `#[ignore = "needs lab server"]` and documented in `docs/testing/lab.md`.

## Before you hand off

Run from the workspace root; all three must pass:

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

A change that adds or changes a prerequisite (system library, toolchain version, command-line tool) also updates `docs/ONBOARDING.md` and `scripts/check-dev-env.sh` / `.ps1`.
