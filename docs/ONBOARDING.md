# Onboarding — FerroLink

Welcome. This page gets a new developer from zero to a first merged task. Read it top to bottom once; afterwards use it as a reference.

**FerroLink** is a cross-platform RDP client and connection manager for sysadmins, written in Rust on top of [IronRDP](https://github.com/Devolutions/IronRDP). It runs on macOS, Windows and Linux, is a drop-in replacement for `mstsc` on the command line, and adds mRemoteNG-style connection and credential management.

## 1. Where things are

| What | Where |
|---|---|
| Product spec, decisions, UX | [`docs/plan/00-overview.md`](plan/00-overview.md) |
| Rules for every contributor | [`CONTRIBUTING.md`](../CONTRIBUTING.md) |
| Architecture, decisions, process model, data files | [`docs/plan/00-overview.md`](plan/00-overview.md) |
| How work is scheduled, reviewed, merged | [`docs/plan/01-workflow.md`](plan/01-workflow.md) |
| Frozen public types and traits between crates | [`docs/plan/02-contracts.md`](plan/02-contracts.md) |
| **Open tasks and their status** | [`docs/plan/STATUS.md`](plan/STATUS.md) |
| Task details (steps, files you own, tests, done criteria) | [`docs/plan/10-mvp-tasks.md`](plan/10-mvp-tasks.md), [`docs/plan/20-v1-tasks.md`](plan/20-v1-tasks.md) |
| Spike results (how to use IronRDP, egui, winit, …) | `docs/notes/` |
| Hand-off notes and reviews per task | `docs/handoff/<ID>.md`, `docs/reviews/<ID>.md` |
| Manual test lab guide | `docs/testing/lab.md` (created by T-030) |
| AI agent definitions (Haiku implementer, Sonnet reviewer/spike) | `docs/agents/` → copied to `.claude/agents/` |

## 2. Prerequisites

### All platforms

| Tool | Version | Why | Install |
|---|---|---|---|
| Git | 2.40+ | worktrees for parallel tasks | git-scm.com or your package manager |
| Rust via rustup | stable, ≥ 1.95 (exact version pinned in `rust-toolchain.toml`) | compiler; rustup installs the pinned toolchain automatically | https://rustup.rs |
| rustfmt, clippy | from the toolchain | formatting and lints (CI gates) | installed by `rust-toolchain.toml` |
| CMake | 3.20+ | builds `aws-lc-sys` (TLS crypto) | package manager / cmake.org |
| cargo-deny | latest | license and advisory checks (CI gate) | `cargo install --locked cargo-deny` |
| cargo-audit | latest | security advisories (CI gate) | `cargo install --locked cargo-audit` |
| gitleaks | 8.25+ | looks for secrets before each commit, before a release tag and in CI | `brew install gitleaks`, `winget install Gitleaks.Gitleaks` or github.com/gitleaks/gitleaks |
| Docker or Podman | current | xrdp and OpenSSH test containers | docker.com / podman.io |
| Claude Code | current | runs the coordinator / agent workflow | https://docs.claude.com (Claude Code) |

Recommended, not required:

| Tool | Why | Install |
|---|---|---|
| sccache | shared compile cache across worktrees (big speed-up) | `cargo install --locked sccache`, then `export RUSTC_WRAPPER=sccache` |
| cargo-nextest | faster test runs | `cargo install --locked cargo-nextest` |
| cargo-dist (`dist`) | release builds (T-032 onwards) | see the cargo-dist docs |
| Editor | VS Code + rust-analyzer extension, or RustRover | |

### macOS (13 Ventura or later)

```sh
xcode-select --install          # C toolchain, needed by aws-lc-sys and others
brew install cmake git          # Homebrew: https://brew.sh
```

Graphics use Metal (built in). The keychain is used for saved credentials; tests never touch it (they use an in-memory store).

### Windows 10/11 (x64 or ARM64)

1. **Visual Studio 2022 Build Tools** with the workload "Desktop development with C++" (MSVC compiler + Windows SDK).
2. **Rust** via `rustup-init.exe`, default host `x86_64-pc-windows-msvc` (or `aarch64-pc-windows-msvc`).
3. **CMake** and **NASM** (NASM is required to build the crypto backend on Windows):
   ```powershell
   winget install Kitware.CMake NASM.NASM Git.Git
   ```
   Make sure `nasm.exe` is on `PATH` (open a new terminal after installing).
4. Graphics use DirectX 12 (or Vulkan); no extra install.

### Linux (Debian/Ubuntu shown; Fedora equivalents below)

```sh
sudo apt install build-essential pkg-config cmake git \
  libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
  libdbus-1-dev libssl-dev \
  libasound2-dev \
  mesa-vulkan-drivers
```

Fedora: `sudo dnf install gcc gcc-c++ pkgconf cmake git libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel libXi-devel dbus-devel openssl-devel alsa-lib-devel mesa-vulkan-drivers`

Why: winit (X11 + Wayland windows and keyboard), D-Bus (Secret Service keyring for saved credentials), ALSA (audio output; required to build), Vulkan (wgpu rendering). For the keyring you need a running Secret Service (GNOME Keyring or KWallet) in your desktop session.

### Test lab (for manual checks)

You do **not** need this to start; automated tests run without it.

- **xrdp container** for quick connect tests — the exact image and command are in `docs/notes/S1.md` once spike S1 is done.
- **Windows Server VMs** (2016, 2019, 2022, 2025) and a Windows 11 VM for the manual matrix in `docs/testing/lab.md`. Microsoft offers evaluation images; ask the project owner whether a shared lab exists before building your own.

## 3. Check your setup

From the repository root:

```sh
./scripts/check-dev-env.sh          # macOS / Linux
```
```powershell
pwsh -File scripts/check-dev-env.ps1   # Windows (PowerShell 7+) — or: powershell -ExecutionPolicy Bypass -File scripts\check-dev-env.ps1
```

The script lists every required tool with OK / MISSING and the install hint. Fix every MISSING item marked *required*.

Once the workspace exists (after task T-000), this must pass:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 4. First-time repository setup

```sh
git clone https://github.com/PV-Electronic/ferrolink.git && cd ferrolink
mkdir -p .claude/agents && cp docs/agents/*.md .claude/agents/   # only if you use Claude Code agents
export RUSTC_WRAPPER=sccache                          # optional, recommended
cargo build --workspace                               # first build downloads and compiles dependencies
```

`./test-run.sh` (Windows: `.\test-run.ps1`) starts the newest test build from `target/installers` with its own settings folder and follows the log.

Once per clone, turn on the commit hook. It stops a commit whose changes look like they hold a secret (`gitleaks`, exceptions in `.gitleaks.toml`), and it adds 1 to the build number (the third part of the version, `1.0.<build>`, kept in `BUILD`):

```sh
git config core.hooksPath .githooks
```

`python3 scripts/bump-build.py --show` prints the version; `--set N` sets the build number. Skip the bump for one commit with `FERROLINK_NO_BUMP=1 git commit ...`. A release tag `v1.0.<build>` must match the version in `Cargo.toml`. Before tagging, run `scripts/pre-release.sh v1.0.<build>`: it checks that the tree is clean, the tag matches `Cargo.toml`, `docs/RELEASE-NOTES.md` has an entry, and that fmt, clippy and the tests pass, the same as CI.

Useful commands after M2:

```sh
cargo run -p ferrolink                    # launcher
cargo run -p ferrolink -- /v:srv01 /admin # direct connect, mstsc syntax
cargo run -p ferrolink -- /?              # help
cargo run -p ferrolink-ui --example gallery   # widget gallery
```

Config lives beside the program (`config/` next to the executable, so `target/debug/config` with `cargo run`). Release builds write logs to the system log folder (`%ProgramData%\FerroLink\logs` on Windows, `~/Library/Logs/FerroLink` on macOS). Development builds, and any run with `/debug` (or `--debug`), also write `logs/` beside the program and log at debug level with state, function and error detail. While developing, pass `--config ./.devconfig` so you never touch that config; logs then go to `.devconfig/logs`. `.devconfig/` is git-ignored.

## 5. How work is organised

- Work is split into **tasks** (`T-xxx` for MVP, `V-xxx` for 1.0, `S*` spikes, `C-*` contract changes). Each task lists the files it **owns**; you change only those files.
- **Waves**: tasks in the same wave can run in parallel because they own different files. A task is **ready** when every task in its *Depends* line is `merged` in `STATUS.md`.
- **Contracts** in `02-contracts.md` are frozen. If one is wrong, report it; don't change it in your task.
- **Dependencies** are declared once in the root `Cargo.toml`. You never edit any `Cargo.toml`; if you need a crate that is missing, mark your task blocked and say which.

### Picking up a task (humans)

1. Open `docs/plan/STATUS.md` and choose a `todo` task whose dependencies are `merged`. Prefer the lowest wave.
2. Tell the coordinator (project owner or the coordinator Claude session) so it is set to `in-progress` with your name in *Notes*. Only the coordinator edits `STATUS.md`.
3. Create a worktree and branch:
   ```sh
   git worktree add ../wt-T-014 -b task/T-014-cli-parser main
   cd ../wt-T-014
   ```
4. Read the task section, the contracts it uses and any spike notes it references. Implement only the files under **Owns**. Write the tests with exactly the listed names.
5. Run the three checks (section 3). Commit as `T-014: <what changed>`.
6. Write `docs/handoff/T-014.md` (template in [`01-workflow.md`](plan/01-workflow.md#done-and-hand-off)). Status `ready-for-review`, or `needs-manual` if some done criteria need a lab server or another OS.
7. Review is done by the Sonnet reviewer agent or a teammate, recorded in `docs/reviews/T-014.md`. Fix findings; the coordinator merges.

### Running the AI workflow (coordinator)

Open Claude Code in the repo root and say: *"Act as coordinator and continue with the next ready wave."* The coordinator follows `docs/plan/01-workflow.md`: it spawns up to 4 Haiku implementers in parallel worktrees, sends each finished task to a Sonnet reviewer, merges on PASS and keeps `STATUS.md` current.

## 6. Coding rules in one minute

Full rules: [`CONTRIBUTING.md`](../CONTRIBUTING.md#code-rules). The ones people trip over:

- No `unwrap()`/`expect()` outside tests. Library errors with `thiserror`, the binary with `anyhow`.
- Never log, print or `Debug`-format a secret. Secrets are `secrecy::SecretString`.
- No `unsafe` (the only exceptions are `ferrolink-ui/src/platform/macos.rs` and the keyboard-grab FFI module in 1.0).
- No blocking network or process work on the UI thread.
- Tests never use your real config directory or OS keychain.
- `cargo fmt`, `clippy -D warnings` and all tests must pass before hand-off.

## 7. Getting help

- Questions about scope or UX: ask the project owner.
- Questions about a task: add them to your hand-off note under "Blocked / requests" and tell the coordinator.
- IronRDP questions: their repository's issues and Matrix channel (linked from the IronRDP README).

## 8. Keeping this page current

Whoever changes a prerequisite (new system library, toolchain bump, new tool) updates this page and both `scripts/check-dev-env.*` in the same commit. The reviewer checks it.
