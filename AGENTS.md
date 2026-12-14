# AGENTS.md — rules for every agent working on FerroLink

These rules apply to implementers (Haiku), spike and contract agents (Sonnet) and reviewers (Sonnet).
When a task file and this file disagree, the task file wins for that task only.

## 1. Scope discipline

- Work on exactly one task id. Read that task in `docs/plan/10-mvp-tasks.md` or `docs/plan/20-v1-tasks.md` in full before writing code.
- Only create or edit files listed under **Owns** in your task. You may read anything.
- If you need a change in a file you do not own, stop and write it under "Blocked / requests" in your hand-off note. Do not edit it.
- Never change a type or signature in `docs/plan/02-contracts.md` or in the code that implements it (`crates/ferrolink-core/src/model.rs`, `crates/*/src/api.rs`). If a contract is wrong, report it; the coordinator creates a contract-change task.
- Do not add features the task does not ask for. Do not "improve" unrelated code.

## 2. Toolchain and workspace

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

## 3. Code rules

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

## 4. Tests

- Every task lists required tests by name. Write them with exactly those names so the reviewer can find them.
- Unit tests live in the same file (`#[cfg(test)] mod tests`). Integration tests in `crates/<crate>/tests/`.
- Tests must not touch the real user config directory or the real OS keychain. Use `tempfile::tempdir()` and the in-memory secret store.
- Tests needing a live RDP server are marked `#[ignore = "needs lab server"]` and documented in `docs/testing/lab.md`.

## 5. Definition of done (implementer)

Before you hand off, run from the workspace root and paste the tail of the output into your hand-off note:

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

All three must pass. Then write the hand-off note (section 7).

**Automated vs manual "Done when" items.** An item is *manual* when it needs a lab Windows server, a GUI check on an OS you cannot run, real user files, a GitHub Actions run or a release tag. Do what you can (for example a documented command to run), list each manual item under "Manual verification" in the hand-off with the exact steps, and use Status `needs-manual` instead of `ready-for-review`. Reviewers judge only the automated items; manual items are executed by the user or by the acceptance runs T-033 / V-042.

## 6. Git

- Work on branch `task/<TASK-ID>-<short-slug>` (for example `task/T-014-cli-parser`). The coordinator creates a git worktree for you.
- Small commits with messages `<TASK-ID>: <what changed>`.
- Never force-push, never rewrite history, never merge into `main` yourself. The coordinator merges after review.

## 7. Hand-off note

Create `docs/handoff/<TASK-ID>.md`:

```
# <TASK-ID> hand-off
Status: ready-for-review | needs-manual | blocked
Branch: task/...
Summary: 2–5 lines of what was built.
Files changed: list
Tests added: list of test names
Check output: tail of fmt/clippy/test
Deviations from task: none | list with reason
Blocked / requests: none | list
```

## 8. Onboarding stays current

A task that adds or changes a prerequisite (system library, toolchain version, CLI tool) also updates `docs/ONBOARDING.md` and `scripts/check-dev-env.sh` / `.ps1`. If those files are not in your Owns list, report the needed change in the hand-off.

## 9. Reviewer rules

See `.claude/agents/ferrolink-reviewer.md`. Reviewers do not write feature code. They may fix typos in their own review file only.
