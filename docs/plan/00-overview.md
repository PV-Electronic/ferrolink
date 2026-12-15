# 00 — Overview: decisions, architecture, waves

This folder is the product spec and the executable plan.

## 1. Decisions

| # | Topic | Decision |
|---|---|---|
| D1 | Name | Product name **FerroLink** by PV-Electronic. Binary `ferrolink`. Crates `ferrolink-*`. |
| D2 | Color depth | 32-bit default. 16-bit offered only if the S1 lab matrix passes on every server version; otherwise hidden. |
| D3 | Window size | 16:9 presets; initial session window = largest preset that fits the work area (see section 5). Live "fit window" resize afterwards. |
| D4 | Zoom | Remote scale 100–200 % (25 % steps) via desktop scale factor, plus client-side smart sizing toggle. |
| D5 | Admin | `/admin` is the name; `/console` and `--console` are aliases. |
| D6 | Preset | "Microsoft RDP direct": TCP 3389, NLA on, TLS, clipboard text on, no gateway, 32-bit, fit window. |
| D7 | Credentials | Prompt before connect if none stored; offer Save / Not now / Never for this host only after authentication succeeded. |
| D8 | Post-quantum | "PQ-ready": crypto agility in MVP; hybrid ML-KEM offer, badge and per-connection policy in 1.0, after spike S3. |
| D9 | Terminal | SSH to Windows OpenSSH in 1.0 (`russh` + `alacritty_terminal`). |
| D10 | Files / gateway | MVP: text clipboard, direct TCP. 1.0: clipboard files, one redirected folder, RD Gateway, SOCKS5/HTTP, SSH jump. |
| D11 | GUI | egui on wgpu. Launcher uses `eframe`. Session windows use `winit` + `egui-winit` + `egui-wgpu` directly, because RDP needs raw scancodes that eframe does not expose. Spike S1 confirms. |
| D12 | Windows / tabs | MVP: one process and window per session. 1.0: optional tabbed workspace process. |
| D13 | Migration | 1.0 imports mRemoteNG `confCons.xml` and RDCMan `.rdg`. |
| D14 | High resolution | MVP single monitor; 4K benchmark in spike S4. |
| D15 | mstsc replacement | Full mstsc command-line syntax accepted (see section 4). |
| D16 | Multi-instance | No single-instance lock. Any number of processes; shared files use locked read-modify-write + reload on change. |

## 2. Architecture

```
apps/ferrolink (bin) ── mode dispatch: launcher | session | edit | list-monitors | help
   │
   ├─ ferrolink-ui ─────────── egui screens: launcher, dialogs, session overlay
   │     └─ uses ferrolink-core (read model), ferrolink-secrets
   ├─ ferrolink-cli ────────── argv → LaunchRequest (pure, no I/O)
   ├─ ferrolink-core ───────── model, resolve(), Store (TOML + lock + watch), recents, .rdp, display math
   ├─ ferrolink-secrets ────── SecretStore trait: keyring impl, memory impl
   ├─ ferrolink-session ────── one tokio runtime per process, one task per session, IronRDP
   │     └─ ferrolink-transport ── TCP connect, rustls config (aws-lc-rs), cert pin verifier, proxies
   └─ (1.0) ferrolink-term, ferrolink-import, ferrolink-vault
```

Process model (MVP):

- `ferrolink` with no connection argument → **launcher process** (eframe window).
- `ferrolink <host|file|/v:...>` → **session process** (winit window), exits when the session ends.
- Launcher "Connect" spawns `ferrolink --session <connection-id>` (or `ferrolink /v:<host>` for a host that is not saved yet) as a child process via `std::env::current_exe()`. The child prompts for credentials itself and saves a new host only after a successful connect.
- Both process types open the same `Store`; there is no IPC in MVP.

## 3. Data on disk

The data lives **beside the program**, so the whole program folder can be moved or copied to another system:

```
FerroLink/              ← folder with the ferrolink executable
├── ferrolink           ← program
└── config/             ← config directory (default; `--config <dir>` replaces it)
```

Log files go to the operating system's log folder in production builds (release, no `--config`). A second copy goes beside the program in development builds (debug) and with `/debug` (or `--debug`), together with debug detail:

| Platform | Production (release) | Development (debug build) or `/debug` | `--config <dir>` |
|---|---|---|---|
| Windows | `%ProgramData%\FerroLink\logs` | plus `logs\` beside the program | `<dir>\logs` |
| macOS | `~/Library/Logs/FerroLink/` | plus `logs/` beside the program | `<dir>/logs` |
| Linux | `logs/` beside the program | `logs/` beside the program | `<dir>/logs` |

| File | Content | Writer rule |
|---|---|---|
| `config/connections.toml` | schema version, defaults, profiles, connections (1.0: folders) | locked read-modify-write, atomic rename |
| `config/settings.toml` | app settings (theme, keyboard grab policy, log level) | same |
| `config/state.toml` | recents (max 50 kept, 10 shown), favorites order, never-save hosts | same |
| `config/ferrolink.lock` | advisory lock file used by all writers | `std::fs::File::lock` (stable since Rust 1.89), held only during a write |
| `logs/ferrolink-<YYYY-MM-DD>-<pid>.log` | per-process log: every error, exception (panic) and warning, from start-up on | files older than 7 days deleted at startup |

Logging starts before the config is opened, so a failure to open the config is also written to the log. `/public` writes no files at all.

Secrets: OS keychain via `keyring`, service name `dev.ferrolink`, account = `SecretKey::to_account()` (see contracts).

## 4. mstsc-compatible command line (summary; full spec in task T-014)

Options are case-insensitive, prefixed by `/` or `-`, value after `:`. GNU forms `--name value` / `--name=value` also accepted.

| Option | Behaviour | Milestone |
|---|---|---|
| `<file.rdp>` positional | connect with file | MVP |
| `/v:<server>[:<port>]` | target; overrides file address | MVP |
| `/admin`, `/console` | admin session | MVP |
| `/f`, `/fullscreen` | full screen | MVP |
| `/w:<n>` `/h:<n>` | fixed size (both required) | MVP |
| `/public` | no persistence (credentials, recents, cache) | MVP |
| `/prompt` | always prompt for credentials | MVP |
| `/edit <file>` | edit dialog for the file | MVP |
| `/l` | list monitors, exit | MVP |
| `/multimon`, `/span` | warning, full screen on current monitor | MVP |
| `/g:<gw>` | RD Gateway (MVP: exit 5 unsupported) | 1.0 |
| `/restrictedAdmin`, `/remoteGuard`, `/shadow:<id>`, `/control`, `/noConsentPrompt` | exit 5 unsupported | later |
| `/migrate` | "not supported", exit 0 | — |
| `/?`, `--help` | help | MVP |
| FerroLink extras: `--user`, `--domain`, `--size WxH`, `--config <dir>`, `--open <name>`, `--session <uuid>`, `--log-level` | | MVP |

Exit codes: 0 normal end, 1 internal error, 2 bad arguments, 3 authentication failed, 4 network/TLS failure, 5 unsupported option, 6 certificate rejected.

## 5. Window sizing and zoom (summary; full spec in task T-018)

- Presets (logical px): 1920×1080, 1600×900, 1366×768, 1280×720, 1024×576.
- Initial client size = largest preset with `w <= work_w - 32` and `h <= work_h - title_bar - 32` (title_bar = 32 logical). Fallback 1024×576.
- Remote resolution = client size × local scale factor (physical px), rounded down to an even width.
- Remote scale default = local scale factor rounded to the nearest of 100/125/150/175/200.
- Smart sizing on: remote resolution fixed, image scaled to the window with aspect ratio kept (letterbox).

## 6. Waves (parallel execution plan)

A wave starts when all tasks it depends on are merged. Tasks inside a wave run in parallel; they own disjoint files.

| Wave | Tasks | Model | Notes |
|---|---|---|---|
| M0 | T-000 scaffold → T-001 contracts | Sonnet, sequential | Everything depends on these |
| M1a | S1 spike ‖ T-010 T-012 T-014 T-015 T-017 T-018 | S1 Sonnet, rest Haiku | Pure code, no IronRDP needed |
| M1b | T-011 T-013 (after T-010, T-012) · T-019 (after S1) · C-0 if S1 changes contracts | Haiku | |
| M2 | T-016 T-020 T-022 (Sonnet) · T-024 T-025 T-026 (Haiku) | mixed | Needs S1 notes + M1 |
| M3 | T-021 (Sonnet) · T-023 T-027 T-028 (Haiku) | mixed | Needs M2 |
| M4 | T-029, T-030 → T-031 (after T-029), T-032 → T-033 | see tasks | Wiring, integration, packaging, MVP acceptance |
| V0 | S2 S3 S4 S6 S7 → C-1 | Sonnet | 1.0 spikes first, then the contract extension |
| V1 | V-010 … V-025 (see 20-v1-tasks.md) | Haiku, some Sonnet | Parallel, disjoint files |
| V2 | V-030 … V-034, V-036 | Haiku | UI on top of V1 |
| V3 | V-040 V-041 → V-035 (alone) → V-042 | Haiku, V-042 Sonnet | Release, scale test, localisation, 1.0 acceptance |

Exact dependencies are in each task's **Depends** line and in STATUS.md; when they disagree with this table, the task wins. Root `Cargo.toml` is owned by T-000 and C-1; between them only the coordinator edits it.

## 7. References

- IronRDP: https://github.com/Devolutions/IronRDP (study `crates/ironrdp-client` and `crates/ironrdp-viewer`)
- mstsc command line: https://learn.microsoft.com/windows-server/administration/windows-commands/mstsc
- MS-RDPBCGR and related specs: https://learn.microsoft.com/openspecs/windows_protocols/ms-rdpbcgr/
- mRemoteNG (import format): https://github.com/mRemoteNG/mRemoteNG
