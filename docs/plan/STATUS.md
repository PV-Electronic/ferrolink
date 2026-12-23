# STATUS — written by the coordinator only

Status values: todo · in-progress · review · changes · merged · blocked

## MVP

| Id | Title | Wave | Model | Depends | Status | Branch | Notes |
|---|---|---|---|---|---|---|---|
| T-000 | Workspace scaffold | M0 | spike (Sonnet) | — | merged | task/T-000-scaffold | licence exceptions approved by owner; CI run is the open manual item |
| T-001 | Contracts as code | M0 | spike (Sonnet) | T-000 | merged | task/T-001-contracts | |
| S1 | Spike: IronRDP in winit/egui | M1a | spike (Sonnet) | T-000 | merged | task/S1-ironrdp | passed on review 4; Windows, GUI and Finder checks are open manual items |
| S8 | Spike: Standard RDP Security (legacy servers) | M2 | spike (Sonnet) | S1 | merged | task/S8-legacy-security | stopped by owner, then superseded by T-035 (the real implementation); the spike files stay in main; branch and worktree deleted |
| T-035 | Legacy servers: Standard RDP Security | M2 | spike (Sonnet) | S8 C-0 | merged | task/T-035-legacy-security | review PASS (7 minor, follow-ups in T-020/T-023/T-030); Windows server untested |
| T-010 | Core model and resolve | M1a | Haiku | T-001 | merged | task/T-010-model | follow-up: stronger tests for folder order, field wiring, depth limit, host case |
| T-011 | Store: files, locking, reload | M1b | Haiku | T-001 T-010 T-012 | merged | task/T-011-store | review PASS (4 minor); CI on Linux/Windows pending |
| T-012 | Store state: recents, favorites | M1a | Haiku | T-001 | merged | task/T-012-store-state | |
| T-013 | .rdp parse/write/mapping | M1b | Haiku | T-001 T-010 | merged | task/T-013-rdpfile | review PASS; fixes: no CR/LF on export, port 0/invalid warnings, no raw values in warnings |
| T-014 | CLI mstsc + GNU parser | M1a | Haiku | T-001 | merged | task/T-014-cli | review PASS; fixes: is_file for positionals, /h help note |
| T-015 | Secrets: keyring + memory | M1a | Haiku | T-001 | merged | task/T-015-secrets | review PASS (3 minor); manual: `cargo test -p ferrolink-secrets -- --ignored keyring_roundtrip` not yet run |
| T-016 | Transport: TCP, TLS, pinning | M2 | spike (Sonnet) | T-001 S1 C-0 | merged | task/T-016-transport | follow-up: tests for wrong host name, PeerIncompatible mapping, TLS 1.3-only under Require; owner decided 2026-12-14: warn when a pinned certificate changes, even if trusted |
| T-017 | UI theme and widgets | M1a | Haiku | T-001 | merged | task/T-017-ui-theme | manual: run the gallery on macOS and Linux |
| T-034 | UI platform conventions | M1b | spike (Sonnet) | T-017 | merged | task/T-034-ui-platform | manual: look on Windows and Linux, VoiceOver and Narrator |
| T-018 | Display math | M1a | Haiku | T-001 | merged | task/T-018-display-math | review PASS (2 minor: tie case in default_scale_rounding test, comment on casts) |
| T-019 | Keyboard scancode table | M1b | Haiku | T-001 S1 | merged | task/T-019-keymap | review PASS (2 minor, informational); manual: ISO macOS Backquote/IntlBackslash check during T-022 |
| T-020 | Session: connect + active stage | M2 | spike (Sonnet) | T-001 T-016 S1 C-0 T-035 | merged | task/T-020-session-engine | review PASS (minor: C8 says spawn_session uses rt, code uses a thread with its own runtime; stage events differ from C8; legacy_security overrides require_nla, not in contract text). Manual: lab Windows server with NLA, legacy path against a real server, reactivation after T-021 |
| T-022 | Session window shell | M2 | spike (Sonnet) | T-001 T-018 T-019 S1 C-0 T-034 | merged | task/T-022-session-window | review PASS (minor: release events dropped while egui wants input can leave keys stuck; cursor reapply after toolbar; trackpad scroll speed; initial size uses monitor not work area). Manual: 60 fps on three OSes, resize, full screen, HiDPI mouse mapping. Stuck-key fix goes to T-029 |
| T-024 | Launcher (easy mode) | M2 | Haiku | T-001 T-010 T-011 T-012 T-017 T-025 C-0 T-034 | merged | task/T-024-launcher | review PASS (4 minor: toast on reload failure, more shortcut tests, -- guard for file args, footer hints); manual: hand-off steps 1-19 |
| T-025 | Connection form + defaults | M2 | Haiku | T-001 T-010 T-017 S1 T-034 T-035 | merged | task/T-025-connection-form | review PASS after 1 fix round; manual: hand-off steps 1-11 once T-024 opens the form; follow-up V-035: label drop-downs |
| T-026 | Binary: dispatch, logging, exit codes | M2 | Haiku | T-001 T-010 T-011 T-013 T-014 T-015 C-0 | merged | task/T-026-binary | review PASS after 1 fix round (/public writes no log, panic exits 1, pin test); manual: hand-off steps |
| T-021 | Session: input, clipboard, resize | M3 | spike (Sonnet) | T-020 | merged | task/T-021-session-input | review PASS (minor/follow-up: set_enabled(true) does not re-announce local text, needs C8b change before T-033; empty format list at connect unverified on Windows, check at T-033; asymmetric size cap). Manual: lab typing US and DE, mouse, wheel, Ctrl+Alt+Del, copy/paste both ways, live resize |
| T-023 | Session overlay pieces | M3 | Haiku | T-017 T-022 T-034 T-035 | merged | task/T-023-overlay | review PASS (minor: toolbar needs a repaint at hide time, Enter read per frame so dialogs must open on state change, default-button and destructive-style choices only covered manually). Manual: visual check on three OSes, default button and Escape, full-screen auto-hide, screen reader names |
| T-027 | OS integration: .rdp file association | M3 | Haiku | T-026 | merged | task/T-027-os-integration | review PASS (minor: objc2 calls to verify on a real Mac, footer says Haiku). Manual: double-click a .rdp on macOS, Linux and Windows |
| T-028 | /edit dialog and /l monitor list | M3 | Haiku | T-013 T-025 | merged | task/T-028-edit-monitors | review PASS. FOLLOW-UP before T-033: apps/ferrolink/src/main.rs must dispatch /edit to run_edit_dialog and /l to monitors::list. Also make spawn_process shared (pub(crate)). Manual: /edit x.rdp saves a file mstsc still opens |
| T-029 | Session controller: wire window, session, store and secrets | M4 | spike (Sonnet) | T-015 T-019 T-020 T-021 T-022 T-023 T-026 | merged | task/T-029-controller | review PASS. FOLLOW-UP: WindowControl::set_title in window.rs (T-022 file) so the title shows Disconnected; test for pin on saved connection. Manual: lab checks in T-029 hand-off |
| T-030 | Integration tests + lab guide | M4 | Haiku | T-020 T-021 | merged | task/T-030-t-030-run | merged e1e9f71; first GitHub run: default tests pass on Linux and macOS; Windows failed on a Unix-only test (fixed in daca1ab); the xrdp lab job failed with no session event in 20 s, cause open (log is now printed on failure) |
| T-031 | Secret-leak test | M4 | Haiku | T-026 T-029 | merged | task/T-031-t-031-run | review PASS (minor: binary logging and panic hook are private so the test uses its own; store scan could also check TOML). FOLLOW-UP in main.rs: parse-error branch ignores --config (main.rs:39) |
| T-032 | Unsigned release builds | M4 | Haiku | T-026 T-027 | merged | task/T-032-t-032-run | merged a1f4047 after review round 2 PASS; installs, test tag and release workflow run are open manual checks |
| C-0 | Contract changes from S1 (only if S1 asks) | M1b | spike (Sonnet) | S1 | merged | task/C-0-contracts | crate switch and second unsafe module approved by PO |
| T-033 | MVP acceptance run | M4 | spike (Sonnet) | all MVP | todo | | all MVP tasks merged; open: manual checks (docs/OPEN-TASKS.md section B, docs/testing/macos-windows-test-set.md) and a green GitHub run on all three OSes |

## 1.0

| Id | Title | Wave | Model | Depends | Status | Branch | Notes |
|---|---|---|---|---|---|---|---|
| C-1 | 1.0 contract extension | V0 | spike (Sonnet) | T-033 S2 S3 S6 S7 | todo | | |
| S2 | Spike: clipboard files, drive | V0 | spike (Sonnet) | T-033 | todo | | |
| S3 | Spike: PQ TLS vs Windows | V0 | spike (Sonnet) | T-033 | todo | | |
| S4 | Spike: high-res performance | V0 | spike (Sonnet) | T-033 | todo | | |
| S6 | Spike: Kerberos, KDC proxy, RD Gateway | V0 | spike (Sonnet) | T-033 | todo | | |
| S7 | Spike: tabs and keyboard grab | V0 | spike (Sonnet) | T-033 | todo | | |
| V-010 | Store: folders, tags, bulk, v2 | V1 | Haiku | C-1 | built, not accepted by hand | | milestone 1 without bulk edit; schema stays 1; tests in crates/ferrolink-core/tests/store_folders.rs |
| V-011 | Credential profile chain | V1 | Haiku | C-1 | built, not accepted by hand | | with the credentials window and the Sign-in choice; docs/design/credentials.md |
| V-012 | Encrypted vault | V1 | spike (Sonnet) | C-1 | todo | | |
| V-013 | Import mRemoteNG | V1 | spike (Sonnet) | C-1 | built, not accepted by hand | | a real mRemoteNG export is not tested; files from 2.7 to 2.9 are tested only with our own files |
| V-014 | Import RDCMan + .rdp batch | V1 | Haiku | C-1 | built, not accepted by hand | | a real .rdg file is not tested |
| V-015 | .rdp gateway keys + export | V1 | Haiku | C-1 | todo | | |
| V-016 | SOCKS5 + HTTP CONNECT | V1 | Haiku | C-1 | todo | | |
| V-017 | SSH jump host | V1 | Haiku | C-1 | todo | | |
| V-018 | RD Gateway + proxy wiring | V1 | spike (Sonnet) | C-1 S6 V-016 V-017 | todo | | |
| V-019 | Kerberos + KDC proxy | V1 | spike (Sonnet) | C-1 S6 V-018 | todo | | |
| V-020 | Clipboard files | V1 | spike (Sonnet) | C-1 S2 | todo | | |
| V-021 | Drive redirection | V1 | Haiku or Sonnet per S2 | C-1 S2 | todo | | |
| V-022 | Audio output | V1 | Haiku | C-1 | todo | | |
| V-023 | PQ policy enforcement | V1 | Haiku | C-1 S3 | todo | | |
| V-024 | Terminal engine | V1 | Haiku | C-1 V-017 | todo | | |
| V-025 | Keyboard grab per OS | V1 | spike (Sonnet) | C-1 S7 | todo | | |
| V-030 | Manager mode | V2 | Haiku | V-010 V-011 T-024 T-025 | todo | | milestone 1 has the folder tree in the launcher (built, not accepted by hand); drag and drop and bulk edit are not in milestone 1 |
| V-031 | Tabbed workspace | V2 | Haiku | S7 V-025 T-029 | todo | | |
| V-032 | Form: 1.0 fields | V2 | Haiku | V-010 V-016 V-017 V-018 | todo | | |
| V-033 | Terminal UI | V2 | Haiku | V-024 V-030 | todo | | |
| V-034 | Import wizard UI | V2 | Haiku | V-013 V-014 | built, not accepted by hand | | wizard and the Import button are in milestone 1; manual checks in docs/testing/release-check.md section 6 |
| V-036 | CLI 1.0 | V2 | Haiku | C-1 V-018 | todo | | |
| V-040 | Signed installers + auto-update | V3 | Haiku | T-032 | todo | | |
| V-041 | Scale and performance tests | V3 | Haiku | V-010 V-030 | todo | | |
| V-035 | German + accessibility | V3 | Haiku | all V2 | todo | | runs alone |
| V-042 | 1.0 acceptance run | V3 | spike (Sonnet) | all 1.0 | todo | | |
