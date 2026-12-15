# 10 — MVP tasks

MVP goal: on macOS, Windows and Linux, type a hostname (or run `ferrolink /v:host`), press Enter, log in, work, and find the connection remembered next time. Full mstsc command-line compatibility, any number of instances.

Task format: **Wave** · **Model** (implementer agent) · **Depends** · **Owns** (only files you may create/edit) · **Reads** · Goal · Steps · Tests (exact names) · Done when.
Paths are relative to the repo root. "Contract Cx" refers to `docs/plan/02-contracts.md`.

Wave summary: M0 (T-000, T-001) → M1 (S1 ‖ T-010, T-012, T-014, T-015, T-017, T-018; then T-011, T-013, T-019) → M2 (T-016, T-020, T-022, T-024, T-025, T-026) → M3 (T-021, T-023, T-027, T-028) → M4 (T-029, T-030 → T-031, T-032) → T-033. The **Depends** line of each task is authoritative.

Done-when items that need a lab server, a GUI on another OS, user files, GitHub Actions or a release tag are *manual*: see AGENTS.md §5. Implementers list them under "Manual verification" and hand off with Status `needs-manual`.

---

## T-000 Workspace scaffold

- Wave M0 · Model: ferrolink-spike (Sonnet) · Depends: — 
- Owns: everything at repo root except `docs/plan/**`, `docs/agents/**`, `docs/ONBOARDING.md`, `scripts/check-dev-env.*`, `.claude/**`, `CLAUDE.md`, `AGENTS.md`. `README.md` already exists: update it, keep the onboarding link.
- Goal: an empty but complete Cargo workspace that builds and passes CI on three OSes.
- Steps:
  1. `git init -b main` if the folder is not a repo yet. Add `.gitignore` (`/target`, `*.swp`, `.DS_Store`, `/spikes/*/target`, `/.devconfig`).
  2. Root `Cargo.toml`: `[workspace]` with `resolver = "2"`, members `crates/*`, `apps/*`; `exclude = ["spikes"]`. `[workspace.package]` edition 2021, license `MIT`, version `0.1.0`.
  3. `[workspace.dependencies]` with current versions (check crates.io). Declare EVERY dependency the whole plan uses now, so no later task edits Cargo.toml:
     - core/infra: anyhow, thiserror, tracing, tracing-subscriber (env-filter, fmt), tracing-appender, serde (derive), serde_json, toml (≥ 0.8), uuid (v4, serde), chrono (serde, clock), directories, secrecy (0.10, serde), zeroize, sha2, hex, base64, parking_lot, crossbeam-channel, gethostname, sys-locale.
     - security/network: keyring (pinned to 3.x on purpose, 4.x has different features; with the platform-native features: `apple-native`, `windows-native`, `sync-secret-service` — without them keyring silently uses a mock store), rustls (aws-lc-rs provider, tls12), tokio-rustls, rustls-platform-verifier, x509-parser, tokio (rt-multi-thread, net, time, sync, macros, io-util), ironrdp (the meta crate with the client features that exist: connector, session, graphics, input, cliprdr, displaycontrol, svc, dvc, rdpsnd, rdpdr — check the crate's feature list).
     - UI: egui, eframe (wgpu feature, no glow), egui-winit, egui-wgpu, winit, wgpu, arboard, rfd. **egui, eframe, egui-winit and egui-wgpu must be the same version; winit and wgpu must be the versions those egui crates require.**
     - 1.0 (declared now, used later): russh, quick-xml, argon2, chacha20poly1305, cpal, alacritty_terminal, fluent-bundle, unic-langid, windows (features for keyboard hooks), criterion.
     - dev: tempfile, proptest, assert_cmd, predicates, rcgen, plist.
     Locking uses `std::fs::File::lock` (stable since Rust 1.89); pin the toolchain to a version ≥ 1.95 (required by egui 0.38).
  4. Create crates with `src/lib.rs` containing only `//! <purpose>` and `#![forbid(unsafe_code)]` (ferrolink-ui: `#![deny(unsafe_code)]`): ferrolink-core, ferrolink-cli, ferrolink-secrets, ferrolink-transport, ferrolink-session, ferrolink-ui. Create `apps/ferrolink` binary (`src/main.rs` prints version).
  5. `rust-toolchain.toml` (a concrete stable version ≥ 1.95, components rustfmt + clippy; if the version differs from what `docs/ONBOARDING.md` and `scripts/check-dev-env.*` state, report it in the hand-off so the coordinator updates them), `rustfmt.toml` (`max_width = 100`), `clippy.toml` if needed, `deny.toml` (licenses allow MIT, Apache-2.0, BSD-2/3-Clause, ISC, Unicode-3.0, Zlib, MPL-2.0 only if a dependency requires it; deny unknown registries; Apache-2.0 stays on the allow list because dependencies such as winit, russh and alacritty_terminal use it, although FerroLink itself is MIT only), and the README update from Owns. `LICENSE` (MIT) already exists; keep it.
  6. `.github/workflows/ci.yml`: matrix ubuntu-latest, windows-latest, macos-latest; steps fmt check, clippy `-D warnings`, test; separate job `cargo deny check` and `cargo audit`. The Linux job installs exactly the apt packages listed in `docs/ONBOARDING.md` (Linux); the Windows job installs NASM (`choco install nasm` or `ilammy/setup-nasm`).
  7. Create empty dirs with `.gitkeep`: `docs/handoff`, `docs/reviews`, `docs/notes`, `docs/testing`, `spikes`.
  8. Write `docs/notes/egui.md`: for the pinned egui/eframe/winit/wgpu versions, short compiling snippets of the APIs the UI tasks use — eframe app skeleton, `TextEdit` with focus, `ComboBox`/popup list, `Modal`/`Window`, context menu, `ctx.request_repaint_after`, keyboard shortcuts (`ctx.input_mut(|i| i.consume_shortcut(..))`), loading an RGBA texture, `ctx.wants_keyboard_input()`, and how egui-winit + egui-wgpu are driven from a raw winit `ApplicationHandler`. Implementers copy from this file instead of guessing APIs.
- Tests: `cargo test --workspace` runs (zero tests OK).
- Done when: the three check commands pass locally; CI file exists; `cargo tree -p ferrolink` resolves with all workspace deps declared (unused deps are fine at this stage); one commit `T-000: workspace scaffold`.

## T-001 Contracts as code

- Wave M0 · Model: ferrolink-spike (Sonnet) · Depends: T-000
- Owns: `crates/*/src/**`, `crates/*/Cargo.toml`, `crates/ferrolink-core/tests/contracts.rs`, `apps/ferrolink/Cargo.toml`, `apps/ferrolink/src/main.rs`
- Reads: 02-contracts.md
- Goal: every type and signature from Contracts C1–C9 exists and compiles, with `todo!()` bodies, so parallel tasks can build against them.
- Rules for stubs: parameters unused by a stub are prefixed with `_` so `-D warnings` passes; do not add crate-level `allow` attributes. Add EVERY dependency each crate will need for MVP and 1.0 (from `[workspace.dependencies]`) to that crate's Cargo.toml now.
- Steps:
  1. ferrolink-core: `model.rs` (C1), `store/mod.rs` (C2 struct, `StorePaths`, files, `StoreError`, all `Store` methods with `todo!()`), `store/io.rs`, `store/lock.rs` (empty `//!` modules), `store/state.rs` with these pure function stubs:
     `pub fn push_recent(state: &mut StateFile, entry: RecentEntry)`, `pub fn visible_recents(state: &StateFile, n: usize) -> Vec<&RecentEntry>`, `pub fn add_never_save(state: &mut StateFile, host: &str)`, `pub fn is_never_save(state: &StateFile, host: &str) -> bool`, `pub fn normalize_favorites(state: &mut StateFile, existing: &[ConnectionId])`.
     `rdpfile.rs` (C3), `display.rs` (C4). Enums `Theme`, `KeyboardGrab`, `OpenSessionsIn` with `Default`.
  2. ferrolink-cli: `api.rs` (C5) + `lib.rs` re-exports; module stubs `mstsc.rs`, `gnu.rs`, `help.rs`.
  3. ferrolink-secrets: `api.rs` (C6), `keyring_store.rs`, `memory_store.rs` stubs.
  4. ferrolink-transport: `api.rs` (C7), `tcp.rs`, `tls.rs`, `verifier.rs` stubs.
  5. ferrolink-session: `api.rs` (C8), empty modules `connect.rs`, `engine.rs`, `framebuffer.rs`, `channels.rs`, `input.rs`, `clipboard.rs`, `resize.rs` (T-020 writes the hook stubs from C8b).
  6. ferrolink-ui: `api.rs` (C9) where each `pub fn` only calls into a module function: `launcher::run`, `session::run_window`, `dialogs::edit_rdp::run`, `monitors::list`. Declare `theme`, `widgets`, `session`, `session::overlay`, `session::window`, `session::controller` as `pub` modules with `#[doc(hidden)]` (examples and integration tests need them). Add `os_integration::take_opened_files() -> Vec<PathBuf>` returning an empty Vec. Create those modules as stubs, plus empty modules: `theme.rs`, `widgets/mod.rs`, `launcher/mod.rs`, `dialogs/mod.rs`, `dialogs/connection_form.rs`, `dialogs/defaults_page.rs`, `dialogs/edit_rdp.rs`, `session/mod.rs`, `session/window.rs`, `session/render.rs`, `session/keymap.rs`, `session/overlay.rs`, `session/cert_dialog.rs`, `session/credential_prompt.rs`, `session/save_bar.rs`, `session/controller.rs`, `monitors.rs`, `os_integration.rs`.
  7. Each module gets a `//!` header naming its owning task (e.g. `//! Owned by T-024: launcher window.`).
  8. Add each crate's dependencies (`workspace = true`).
- Tests: `contracts_compile` in `crates/ferrolink-core/tests/contracts.rs` that constructs one value of each C1 type and serializes a `ConnectionsFile` with `toml::to_string` (bodies that hit `todo!()` must not be called).
- Done when: `cargo check --workspace --all-targets` passes; clippy `-D warnings` passes without crate-level allows; every signature matches 02-contracts.md in names and types.

---

## S1 Spike: IronRDP session in a winit/egui window

- Wave M1 · Model: ferrolink-spike (Sonnet) · Depends: T-000
- Owns: `spikes/s1/**`, `docs/notes/S1.md`
- Goal: prove and document the exact integration path every session task will copy.
- Questions to answer in `docs/notes/S1.md` (each with working code):
  1. Exact IronRDP crate names, versions and features for an async (tokio) client: connector, TLS upgrade, CredSSP/NLA with NTLM, active stage, graphics decode to RGBA, pointer updates. Start from `crates/ironrdp-client` and `crates/ironrdp-viewer` in the IronRDP repo.
  2. How to run the TLS upgrade with **our own** `rustls::ClientConfig` (needed for cert pinning and PQ groups), and how to get the server public key IronRDP needs for CredSSP from that connection.
  3. How to send scancode keyboard, Unicode, mouse and wheel input (fast-path input).
  4. Text clipboard both ways with the IronRDP clipboard crate, bridged to `arboard`.
  5. Display control: live resize and desktop scale factor change without reconnecting. Which server versions support it.
  6. Color depth: does 16-bit work against Server 2016, 2019, 2022, 2025 and Windows 11? Record per version.
  7. Window shell: a winit event loop + egui-winit + egui-wgpu rendering the framebuffer as a texture, updating only dirty rectangles (`queue.write_texture` with a sub-region), with an egui overlay on top. Confirm raw keys: winit `KeyEvent.physical_key` → `KeyCode`, and how to read the native scancode where available.
  8. Keyboard grab: what each OS allows (Windows needs a low-level keyboard hook for Win/Alt+Tab; macOS needs accessibility permission or loses Cmd+Tab; Wayland vs X11). Recommend the MVP approach and whether `unsafe` FFI is needed (name the file and task that would own it).
  9. A connect against `xrdp` in a container works for CI (`docker run -p 3389:3389 ...`); give the image and command.
  10. Certificate trust after the handshake: our verifier accepts an untrusted cert and records it; the session then waits for the user before CredSSP. Test that a 60 s wait before CredSSP does not make the server drop the connection, against each server version.
  11. macOS: double-clicking a .rdp starts the app with an empty argv and delivers the file as an Apple "open documents" event. Does the pinned winit expose it (and how), or is a small `objc2` delegate needed? Give the code for `os_integration::take_opened_files()`.
  12. Display control: `DesktopScaleFactor` accepts 100–500, but `DeviceScaleFactor` only 100, 140 or 180. Give the mapping from our 100/125/150/175/200 steps to the pair the server accepts.
  13. Write the concrete IronRDP types for the C8b hook stubs (connector builder type, fast-path event type, cliprdr backend type, display-control PDU type) so T-020 can freeze them.
- Done when: notes answer all 13 questions with compiling snippets and list any contract changes needed (C7/C8) with exact proposed signatures (the coordinator turns them into task C-0 before T-016/T-020 start). Manual: `spikes/s1` connects to a Windows Server, shows the desktop, accepts keyboard/mouse, resizes.

---

## C-0 Contract changes from S1

- Wave M1 · Model: ferrolink-spike (Sonnet) · Depends: S1. The owner (PO) approved the crate switch and the second `unsafe` module on 2026-12-14
- Owns: `docs/plan/02-contracts.md`, `crates/*/src/**` (types, signatures and stubs only), `crates/*/Cargo.toml`, root `Cargo.toml` and `Cargo.lock`, `deny.toml`, `.cargo/audit.toml`, `AGENTS.md` (section 3 only)
- Reads: docs/notes/S1.md
- Steps:
  1. C7: add `server_public_key(cert_der: &[u8]) -> Result<Vec<u8>, TransportError>`.
  2. C8: add `InputEvent::Pause`, `SessionEvent::ResizeAvailable`, `SessionConfig::require_nla`. Replace the derived `Debug` of `InputEvent` with a hand-written one that prints the variant name only (keep `Clone, PartialEq`), with a test.
  3. C8b: the hook signatures in the notes. `ClipEvent` and `ClipAction` get a hand-written `Debug` or none.
  4. Workspace (approved): replace the `ironrdp` meta crate with the individual crates and remove the RUSTSEC-2026-0620 ignore. Add `objc2-core-services` to `objc2-foundation`. Add `log` and `tracing-log` to `[workspace.dependencies]` (T-026 test).
  5. Stubs: `install_open_handler`, `ferrolink-ui/src/platform/{mod.rs,macos.rs}`, `mod platform;` in `lib.rs`.
  6. `AGENTS.md` section 3 (approved): allow `platform/macos.rs` as a second `unsafe` module.
- Done when: fmt, clippy, test, `cargo deny check` and `cargo audit` pass; code and 02-contracts.md agree.

---

## T-034 UI platform conventions (review fixes)

- Wave M1 · Model: ferrolink-spike (Sonnet) · Depends: T-017
- Owns: `crates/ferrolink-ui/src/theme.rs`, `crates/ferrolink-ui/src/widgets/**`, `crates/ferrolink-ui/examples/gallery.rs`
- Reads: docs/design/ui-guidelines.md
- Steps: fix the UI review findings. Keep existing public signatures; add `primary_button`, `destructive_button` and a dialog button row that orders by platform. Platform values are pure functions taking the platform, so all three are tested on any OS. A missing or unreadable system font falls back to the built-in fonts without a panic. No new dependency and no `unsafe`.
- Tests: each platform's metrics and palette contrast; font fallback; glyphs; button order; inline bar layout; toast pause; accessible names.
- Done when: the UI guidelines hold; fmt, clippy and test pass.

---

## S8 Spike: servers that only offer Standard RDP Security

- Wave M2 · Model: ferrolink-spike (Sonnet) · Depends: S1
- Owns: `spikes/s8/**`, `docs/notes/S8.md`
- Why: the owner requires FerroLink to connect to such servers without changing them (2026-12-14). `ironrdp-connector` 0.12 supports only ENCRYPTION_LEVEL_NONE.
- Goal: find out whether and how the RC4 variant (MS-RDPBCGR 5.3, 5.4) can be added, prove it against xrdp with `security_layer=rdp`, and estimate the product work.
- Rules: implement from Microsoft's open specification; do not copy code under a licence other than MIT-compatible, and record any source in THIRD-PARTY-NOTICES. Off unless explicitly enabled; the user must confirm a warning before credentials are sent.
- Done when: notes answer yes/no with evidence, the integration path (upstream, fork or wrapper), the effort, the risks and the contract changes.

---

## T-035 Legacy servers: Standard RDP Security (RC4)

- Wave M2 · Model: ferrolink-spike (Sonnet) · Depends: S8 (partial, continued here), C-0
- Why: owner requirement (2026-12-14): connect to servers that offer only Standard RDP Security, without changing them.
- Owns: `crates/ferrolink-transport/src/rdpsec/**`, `crates/ferrolink-transport/src/lib.rs` (module line), `crates/ferrolink-transport/Cargo.toml`, `crates/ferrolink-transport/fuzz/**`, `crates/ferrolink-transport/tests/rdpsec_*.rs`, the contract additions below in `docs/plan/02-contracts.md`, `model.rs` and `api.rs` (types and stubs only), `spikes/s8/**`, `docs/notes/S8.md`
- Reads: docs/notes/S8.md, docs/notes/S1.md (logging rules), docs/help/server-without-tls.md
- Steps:
  1. Finish S8: re-run flood plus resize at `crypt_level=high` and find the cause of the crash; fix it if it is ours. Complete the notes.
  2. Move the filter into `ferrolink-transport::rdpsec` (implemented from MS-RDPBCGR; no code copied from other projects). Hostile input never panics: no `unwrap`, `expect`, unchecked indexing or arithmetic overflow; bounded buffers. Add a fuzz target for the frame parser.
  3. Contracts (state each in 02-contracts.md): `ConnectionSettings::legacy_security: Option<bool>` (default false; `.rdp` mapping noted for T-013), `SessionConfig::legacy_security: bool`, and a `DisconnectReason`/error for "server only supports Standard RDP Security" that the UI can answer.
  4. Never log keys, random values, decrypted payloads, credentials or typed input. Keys are zeroed on drop.
  5. Tests: key derivation, MAC, RC4 at 40/56/128 bit, key update after 4096 packets, both directions, slow-path and fast-path, proprietary and X.509 certificates, refusal of FIPS and of mismatched offers, malformed frames rejected without panic; xrdp container test (ignored by default) at none/low/medium/high.
- Leave for other tasks (state in the hand-off): T-020 retries the X.224 request with `PROTOCOL_RDP` only when `legacy_security` is on and the server answered "only supports Standard RDP Security"; T-023 warning dialog before credentials are sent; T-025 the per-connection switch; T-030 xrdp test in CI.
- Done when: steps 1-5 done; fmt, clippy, test, `cargo deny check` and `cargo audit` pass; Windows server marked as an open manual check.

---

## T-010 Core model and settings resolution

- Wave M1 · Model: ferrolink-implementer · Depends: T-001
- Owns: `crates/ferrolink-core/src/model.rs`
- Reads: Contract C1
- Steps:
  1. `ResolvedSettings::microsoft_rdp_direct()`: port 3389, username None, domain None, admin false, display FitWindow, color Bpp32, remote_scale None, smart_sizing false, clipboard Text, prompt false, gateway None, pq Prefer, redirect_folder None, audio false, ssh_port 22, ssh_username None.
  2. `Connection::new(host)`: trim; lowercase is NOT applied to `host` (keep as typed); `name` = part before first `.` unless host parses as `std::net::IpAddr`, then the full host. Fresh `Uuid::new_v4()`. Everything else default/empty.
  3. `resolve()`: for each field take the first `Some` from, in this order: `conn.settings`; the profile whose id = `conn.profile` (if found); then for each folder walking `conn.folder` → `parent` (nearest first; stop on cycles by tracking visited ids; stop after 32 levels): that folder's `settings`, then that folder's profile; finally `defaults`. For `Option` fields in `ResolvedSettings` (username, domain, remote_scale_percent, redirect_folder, ssh_username) the result is the first `Some` or the default's value.
  4. Implement a private macro or helper to avoid 16 copy-pasted blocks.
- Tests: `preset_values`, `new_derives_short_name`, `new_ip_keeps_full_name`, `new_ipv6_keeps_full_name`, `resolve_connection_overrides_defaults`, `resolve_profile_between_connection_and_defaults`, `resolve_connection_profile_beats_folder`, `resolve_folder_profile_after_folder_settings`, `resolve_folder_chain_nearest_wins`, `resolve_folder_cycle_terminates`, `resolve_missing_profile_ignored`, `serde_roundtrip_connection_toml`.
- Done when: all tests pass; `resolve` has no `unwrap`; doc comments on all pub items.

## T-011 Store: files, locking, atomic writes, reload

- Wave M1b · Model: ferrolink-implementer · Depends: T-001, T-010, T-012
- Owns: `crates/ferrolink-core/src/store/mod.rs`, `crates/ferrolink-core/src/store/io.rs`, `crates/ferrolink-core/src/store/lock.rs`, `crates/ferrolink-core/tests/store_multiprocess.rs`
- Reads: Contract C2, `store/state.rs` (function signatures only; T-012 implements them)
- Steps:
  1. `lock.rs`: `pub(crate) struct WriteLock(File)`; `acquire(path) -> Result<WriteLock>` opens/creates the lock file and calls `std::fs::File::lock()` (exclusive, blocking; fine because writes are short); `unlock()` in `Drop`.
  2. `io.rs`: `read_toml<T: DeserializeOwned + Default>(path) -> Result<(T, FileStamp)>` where missing file → `T::default()`; `FileStamp { len: u64, sha256: [u8; 32] }` of the file bytes (mtime alone misses same-size writes within one timestamp tick). `write_toml_atomic<T: Serialize>(path, value)`: write to `path.with_extension("toml.tmp")`, `sync_all`, `rename` over the target (on Windows, `std::fs::rename` replaces; if it fails with PermissionDenied retry 5× with 20 ms sleeps); on Unix also open the parent directory and `sync_all` it after the rename.
  3. `Store::open`: create dir (`create_dir_all`), read the three files, reject `schema_version > 1` with `Schema`; a missing or zero `schema_version` is treated as 1 and written as 1 on the next write.
  4. Every mutating method uses one private helper `fn mutate_connections(&mut self, f: impl FnOnce(&mut ConnectionsFile) -> Result<R>) -> Result<R>`: acquire lock → re-read file from disk → apply `f` → write atomic → update memory + stamp → release. Same helper pattern for settings and state files. State-mutating methods call the pure functions in `store/state.rs`.
  5. `open_read_only`: same reads but never creates the directory or files (missing → defaults); every mutating method returns `Ok` without touching disk (memory is still updated so the UI behaves normally).
  6. `reload_if_changed`: re-read each file's bytes, compare length + hash with the stored stamp, re-parse changed files. (Files are small; this runs every 2 s.)
  7. `find`: case-insensitive; rank exact name/host match first, then prefix matches, then substring; ties by name. `find_exact`: exact case-insensitive match on name or host.
  8. `defaults()`: start from `microsoft_rdp_direct()` and apply `defaults` overrides using `model::resolve` with an empty connection (create a private helper; do not change the contract).
- Tests: `open_creates_files`, `read_only_does_not_create_dir`, `upsert_then_reopen_persists`, `delete_returns_removed`, `delete_missing_is_not_found`, `concurrent_writers_do_not_lose_updates` (in `tests/store_multiprocess.rs`: two `Store` instances on the same temp dir, each upserts 50 different connections in alternating order from 2 threads; final file has 100), `reload_detects_external_change`, `read_only_never_writes` (file mtimes unchanged), `rejects_future_schema`, `find_ranks_exact_then_prefix`, `atomic_write_leaves_no_tmp_file`.
- Done when: all tests pass on all OSes in CI; no lock is held while calling user callbacks other than the mutation closure.

## T-012 Store state: recents, favorites, never-save hosts

- Wave M1 · Model: ferrolink-implementer · Depends: T-001
- Owns: `crates/ferrolink-core/src/store/state.rs`
- Steps:
  1. `push_recent`: remove any existing entry with the same `(connection_id, host lowercased, port)`; insert at front; truncate to 50.
  2. `visible_recents(n)`: first `n` entries (already newest first).
  3. `add_never_save`: lowercase, trim, dedupe. `is_never_save`: case-insensitive.
  4. `normalize_favorites(existing)`: drop ids not in `existing`; keep order; no duplicates.
- Tests: `push_recent_dedupes_and_moves_to_front`, `push_recent_caps_at_50`, `visible_recents_limits`, `never_save_case_insensitive`, `normalize_favorites_drops_missing`.
- Done when: pure functions, no I/O, 100 % of branches tested.

## T-013 .rdp file parse, write and mapping

- Wave M1b · Model: ferrolink-implementer · Depends: T-001, T-010
- Owns: `crates/ferrolink-core/src/rdpfile.rs`, `crates/ferrolink-core/tests/fixtures/rdp/**`
- Reads: Contract C3
- Steps:
  1. `parse`: if bytes start with `FF FE` or contain a `0x00` in the first 4 bytes → decode UTF-16LE (`u16::from_le_bytes` pairs, `String::from_utf16_lossy`); else UTF-8 (strip a UTF-8 BOM). Split lines on `\n`, trim `\r` and surrounding whitespace, skip empty lines. Each line: `name:type:value` where `name` may contain spaces, `type` is one char `s|i|b`, value is the rest (may contain `:`). Split with `splitn(3, ':')`. A line with fewer than 2 colons or a type other than `s|i|b` is skipped and described in `RdpFile.warnings` (never a hard error). `InvalidLine` is not returned by `parse`.
  2. `get` case-insensitive on name; `set` replaces the first match (keeping position) or appends.
  3. `to_utf16le_bytes`: BOM `FF FE`, each entry `name:type:value\r\n` in UTF-16LE.
  4. `to_connection` mapping (anything else goes to `extra_rdp` with key `name:type`):
     - `full address:s:` → host and port. Formats: `host`, `host:port`, `[v6]:port`, `v6` (more than one colon, no brackets = IPv6 without port). Missing → `NoAddress`.
     - `server port:i:` → port (only if `full address` had no port).
     - `username:s:` → if it contains `\`, split into domain + user; else username. `domain:s:` → domain (wins over split).
     - `administrative session:i:1` or `connect to console:i:1` → admin_session true.
     - `screen mode id:i:2` → Fullscreen; `1` with `desktopwidth`/`desktopheight` → Fixed{w,h}; `1` without them → FitWindow; `smart sizing:i:1` → smart_sizing. `dynamic resolution:i:1` alone → FitWindow; modern mstsc writes it next to a fixed size, so when `desktopwidth`/`desktopheight` are also present keep Fixed and add the warning "dynamic resolution ignored because a fixed size is set".
     - `session bpp:i:` 15|16 → Bpp16, 24|32 → Bpp32, other → warning + Bpp32.
     - `redirectclipboard:i:` 0 → Off, 1 → Text.
     - `prompt for credentials:i:1` → prompt true.
     - `desktopscalefactor:i:` → remote_scale_percent if in 100..=200 (round to step 25).
     - `gatewayhostname:s:` non-empty with `gatewayusagemethod:i:` 1 or 2 → Gateway::RdGateway{host, port 443 (or the `:port` in the value), use_target_credentials: `promptcredentialonce:i:1`} plus warning "RD Gateway is supported from 1.0" in MVP. Keep `gatewaycredentialssource` in `extra_rdp` unchanged.
     - `authentication level:i:0` or `enablecredsspsupport:i:0` → warning "this file disables server authentication or NLA; FerroLink always uses NLA and verifies the certificate".
     - `password 51:b:` → dropped, warning "stored mstsc passwords are Windows-only and were not imported".
     - name = `full address` host short name.
  5. `from_connection`: write the keys above from `resolved` (always `full address` with port if not 3389, `screen mode id`, `desktopwidth/height` for Fixed, `session bpp`, `administrative session`, `redirectclipboard`, `prompt for credentials`, `dynamic resolution`, `smart sizing`, `username` as `DOMAIN\user` when domain set), then all `extra_rdp` entries unchanged EXCEPT `signature:s` and `signscope:s` (a signature is invalid after any edit; drop both).
  6. Fixtures (exact contents, UTF-8 unless noted):
     - `basic_utf8.rdp`: `full address:s:srv01.corp.local`, `username:s:CORP\admin`, `screen mode id:i:1`, `desktopwidth:i:1280`, `desktopheight:i:720`, `session bpp:i:32`.
     - `mstsc_utf16.rdp`: same keys plus `redirectclipboard:i:1`, written UTF-16LE with BOM and CRLF (generate it in a test helper and commit the bytes).
     - `ipv6.rdp`: `full address:s:[fe80::1]:3390`.
     - `gateway.rdp`: `full address:s:srv02`, `gatewayhostname:s:gw.corp.local:8443`, `gatewayusagemethod:i:1`, `promptcredentialonce:i:1`, `gatewaycredentialssource:i:0`.
     - `admin_fullscreen.rdp`: `full address:s:10.0.0.5`, `administrative session:i:1`, `screen mode id:i:2`, `password 51:b:01000000D08C9DDF`.
     - `unknown_keys.rdp`: `full address:s:srv03`, `audiocapturemode:i:1`, `camerastoredirect:s:*`, `signature:s:AAAA`, `signscope:s:Full Address`, `garbage line without colons`.
- Tests: `parse_utf8`, `parse_utf16_bom`, `parse_value_with_colons`, `address_host_port`, `address_ipv6_bracketed`, `address_ipv6_bare`, `username_with_domain_split`, `admin_from_connect_to_console`, `fixed_size_and_fullscreen`, `dynamic_resolution_wins`, `password_blob_dropped_with_warning`, `gateway_mapped_with_warning`, `gateway_port_parsed`, `dynamic_resolution_with_fixed_keeps_fixed`, `invalid_line_skipped_with_warning`, `signature_dropped_on_export`, `nla_disabled_warning`, `roundtrip_keeps_unknown_keys`, `write_is_utf16le_with_bom_crlf`, `missing_address_errors`.
- Done when: all tests pass; no panics on random input (`proptest` test `parse_never_panics` over arbitrary bytes).

## T-014 Command line: mstsc + GNU parser

- Wave M1 · Model: ferrolink-implementer · Depends: T-001
- Owns: `crates/ferrolink-cli/src/**` except `api.rs` signatures (bodies of `parse`, `help_text`, `exit_code` are yours)
- Reads: Contract C5, 00-overview §4
- Steps:
  1. Do NOT use clap derive for the mstsc syntax; write a small hand-written tokenizer (`mstsc.rs`) because mstsc uses `/name:value` and case-insensitive names. `gnu.rs` handles `--name value`, `--name=value`, `-h`.
  2. Normalize each token: if it starts with `/` or a single `-` followed by a letter and the name (before `:`) case-insensitively matches a known mstsc option, treat it as mstsc (`-v:host` == `/v:host`). On Linux/macOS a positional path starting with `/` that is not a known option name must be treated as a file path (example `/home/me/a.rdp`): check "known option" first, then "existing file or ends with .rdp".
  3. Options (case-insensitive): `v` (value required: `host`, `host:port`, `[v6]` or `[v6]:port`; bare IPv6 with several colons and no brackets = host without port), `g` (value), `admin`, `console`, `f`, `fullscreen`, `w` (u16 ≥ 200), `h` (u16 ≥ 200), `public`, `multimon`, `span`, `l`, `edit` (next token = file), `restrictedadmin`, `remoteguard`, `prompt`, `shadow` (value), `control`, `noconsentprompt`, `migrate`, `?`. GNU: `--help`, `--version`, `--admin`, `--console`, `--fullscreen`, `--size WxH`, `--user U` (may be `DOM\U` or `U@DOM`), `--domain D`, `--config DIR`, `--open NAME`, `--session UUID`, `--log-level L`, `--public`, `--prompt`.
  3b. Positional tokens (not an option): ends with `.rdp` (case-insensitive) or is an existing file → `.rdp` file; otherwise → host (`host`, `host:port`, `[v6]:port`), same as `/v:`. So `ferrolink srv01` works like `ferrolink /v:srv01`.
  3c. `-h` / `/h` rule: bare `-h` (no `:`) is help; `-h:<n>` / `/h:<n>` is height. `/?` is always help.
  4. Mapping rules:
     - `/w` without `/h` or vice versa → `Invalid`.
     - `/w`+`/h` or `--size` → `overrides.display = Fixed`; `/f` → Fullscreen (wins over size, add warning "fullscreen overrides /w /h").
     - `/admin` or `/console` → `admin_session = Some(true)`. `/restrictedadmin` → `Unsupported` (reason "restricted admin needs Kerberos credential delegation; planned later").
     - `/multimon`, `/span` → warning "multi-monitor is not supported yet; using full screen on the current monitor" + Fullscreen.
     - `/g` → `Unsupported` in MVP (reason "RD Gateway arrives in 1.0").
     - `/remoteguard`, `/shadow`, `/control`, `/noconsentprompt` → `Unsupported`.
     - `/migrate` → `Help("mstsc /migrate is not supported by FerroLink")`.
     - `/l` → `ListMonitors`; `/edit F` → `Edit(F)`; `/?`, `--help`, `-h` → `Help(help_text())`; `--version` → `Version`.
     - Positional `.rdp` file + `/v` → `RdpFileWithHost`; file only → `RdpFile`; `/v` only → `Host`; `--open` → `Saved`; `--session` → `SessionId` (invalid UUID → `Invalid`).
     - No target and no mode option → `Launcher`. Options like `/admin` without a target → `Invalid { option: "/admin", reason: "needs /v:<server> or a .rdp file" }`.
     - Unknown `/x` or `--x` → `Unknown`. Two targets (two files, or two `/v`) → `Invalid`.
     - `/prompt`/`--prompt` → `prompt_for_credentials = Some(true)`; `/public`/`--public` → `public_mode = true`.
  5. `help_text()`: an mstsc-style usage block listing every supported option with one line each, a section "Not supported yet" listing the Unsupported ones, and the exit codes table from 00-overview §4.
  6. `exit_code`: Unknown/Invalid 2, Unsupported 5.
- Case table (input → expected; implement as a table-driven test `case_table` in addition to the named tests):

  | Args | Expected |
  |---|---|
  | (none) | `Launcher` |
  | `srv01` | `Connect(Host{srv01, None})` |
  | `/v:srv01:3390 /admin` | `Connect(Host{srv01, Some(3390)})`, admin Some(true) |
  | `-V:SRV01 /F` | `Connect(Host{SRV01, None})`, display Fullscreen |
  | `/v:[fe80::1]:3390` | `Host{fe80::1, Some(3390)}` |
  | `/v:fe80::1` | `Host{fe80::1, None}` |
  | `a.rdp` | `Connect(RdpFile(a.rdp))` |
  | `a.rdp /v:other` | `Connect(RdpFileWithHost{a.rdp, other, None})` |
  | `/home/me/x.rdp` | `Connect(RdpFile(/home/me/x.rdp))` |
  | `/v:s /w:1600 /h:900` | display Fixed{1600, 900} |
  | `/v:s /w:1600` | `Err(Invalid)` exit 2 |
  | `/v:s /w:1600 /h:900 /f` | Fullscreen + warning |
  | `/v:s /multimon` | Fullscreen + warning |
  | `/v:s /g:gw` | `Err(Unsupported)` exit 5 |
  | `/v:s /public /prompt` | public_mode true, prompt Some(true) |
  | `--user CORP\bob --size 1280x720 srv` | username "bob", domain "CORP", Fixed{1280,720} |
  | `/edit a.rdp` | `Edit(a.rdp)` |
  | `/l` | `ListMonitors` |
  | `-h`, `/?`, `--help` | `Help(..)` |
  | `--version` | `Version` |
  | `/admin` | `Err(Invalid)` "needs /v:<server> or a .rdp file" |
  | `/x` | `Err(Unknown)` |
  | `--session 6f1c…` (valid UUID) | `Connect(SessionId(..))` |
  | `--open "Web 1"` | `Connect(Saved("Web 1"))` |
  | `--config /tmp/c --log-level debug` | `Launcher`, config_dir and log_level set |

- Tests (table-driven where possible, in `tests` module of `lib.rs`): `empty_args_is_launcher`, `v_host`, `v_host_port`, `v_ipv6_bracketed_port`, `v_ipv6_bare`, `case_insensitive_and_dash_prefix`, `rdp_file_positional`, `rdp_file_with_v_override`, `unix_absolute_path_is_file`, `admin_and_console_alias`, `fullscreen_overrides_size_with_warning`, `w_without_h_invalid`, `size_gnu`, `user_with_domain_backslash`, `multimon_warns_and_fullscreen`, `gateway_unsupported_exit_5`, `restrictedadmin_unsupported`, `shadow_unsupported`, `public_mode`, `prompt_flag`, `edit_mode`, `list_monitors_mode`, `help_variants`, `unknown_option_exit_2`, `two_targets_invalid`, `admin_without_target_invalid`, `session_uuid`, `open_saved`, `config_dir_and_log_level`, `bare_host_positional`, `dash_h_is_help_but_h_colon_is_height`, `case_table`.
- Done when: all tests pass; `parse` performs no I/O except the `exists()` check for positional paths (document it); help text fits 100 columns.

## T-015 Secrets: keyring and memory stores

- Wave M1 · Model: ferrolink-implementer · Depends: T-001
- Owns: `crates/ferrolink-secrets/src/**` (bodies only for `api.rs`)
- Reads: Contract C6
- Steps:
  1. `Credentials::from_input`: `DOM\user` → domain DOM, username user; `user@dom` → keep username `user@dom` as UPN, domain None; plain → username + given domain. Trim whitespace. Manual `Debug` printing `Credentials { username: "...", domain: ..., password: "<redacted>" }`.
  2. Serialization for storage: private `StoredCreds { username, domain, password: String }` → JSON via `serde_json` (declared by T-000/T-001). Zeroize the JSON `String` after use (`zeroize::Zeroize`).
  3. `KeyringStore`: `keyring::Entry::new("dev.ferrolink", &key.to_account())`; `get` maps `NoEntry` to `Ok(None)`; `delete` maps `NoEntry` to `Ok(())`; other errors → `Backend(e.to_string())` (make sure the error string contains no secret).
  4. `MemoryStore`: `parking_lot::Mutex<HashMap<SecretKey, (String, Option<String>, SecretString)>>`.
  5. `default_store()`: try a probe (`Entry::new(service, "probe").get_password()` — `NoEntry` means available); on platform failure log `warn!` and return `MemoryStore`.
- Tests: `from_input_backslash`, `from_input_upn`, `from_input_plain_with_domain`, `debug_redacts_password`, `memory_store_roundtrip`, `memory_store_delete_missing_ok`, `account_names`, and `keyring_roundtrip` marked `#[ignore = "touches real keychain"]`.
- Done when: tests pass; `grep -R "expose_secret" crates/ferrolink-secrets/src` shows uses only in (de)serialization.

## T-016 Transport: TCP, TLS config, certificate pinning

- Wave M2 · Model: ferrolink-spike (Sonnet: custom rustls verifier) · Depends: T-001, S1 (and C-0 if S1 changed C7)
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Add `server_public_key` (contract C7, task C-0). Disable TLS session resumption.
- Owns: `crates/ferrolink-transport/src/**` (bodies only for `api.rs`)
- Reads: Contract C7
- Steps:
  1. `connect_tcp`: resolve with `tokio::net::lookup_host((host, port))`; try each address in order with `tokio::time::timeout(timeout, TcpStream::connect(addr))`; set `TCP_NODELAY`. Map errors: no addresses → `Dns`, all timed out → `Timeout`, `ConnectionRefused` → `Refused`.
  2. `verifier.rs`: `PinVerifier` implementing `rustls::client::danger::ServerCertVerifier`. In `verify_server_cert`: compute SHA-256 of the leaf DER (`sha2`), parse subject/issuer/not_after with `x509-parser`; run the platform verification with `rustls-platform-verifier` to set `chain_valid`. Record `(PresentedCert, CertCheck)` in `PinState`: `ChainValid` if chain-valid, else `PinMatched` if the pin's hash equals the leaf hash, else `Untrusted`. **Always accept the handshake** — the verifier never blocks on the user; the session (T-020) asks the user after the handshake and before CredSSP, and closes the connection on Reject. Signature verification methods delegate to the provider's `verify_tls12_signature` / `verify_tls13_signature` (signatures are always checked).
     Note: RDP servers usually present self-signed certs whose name does not match; that is the normal path, which is why trust-on-first-use exists.
  3. `tls.rs`: `tls_client_config(...)`: `rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))`, protocol versions TLS 1.3 and 1.2, `.dangerous().with_custom_certificate_verifier(verifier)`, `.with_no_client_auth()`. In MVP the PQ policy only selects the kx group order: `Off` → provider default groups without ML-KEM hybrids; `Prefer` → provider default (aws-lc-rs puts `X25519MLKEM768` first in recent rustls); `Require` → only hybrid groups. Log the chosen groups at debug.
  4. `tls_info`: version from `conn.protocol_version()`, cipher from `negotiated_cipher_suite()`, group from `negotiated_key_exchange_group()` (name via `Debug` of `NamedGroup`), `pq_hybrid` = group name contains "MLKEM".
  5. `map_handshake_error`: if `policy == Require` and the rustls error is a handshake failure / no shared group (`PeerIncompatible` or `AlertReceived(HandshakeFailure)`), return `PqRequired`; else `Tls(msg)`.
- Tests: `connect_tcp_refused_maps_error` (bind a listener, drop it, connect), `connect_tcp_success` (local listener), `connect_tcp_dns_failure` (host `nonexistent.invalid`), `verifier_pin_match_records_pinmatched`, `verifier_self_signed_records_untrusted`, `verifier_records_fingerprint_and_subject`, `pq_require_has_only_hybrid_groups`, `pq_off_has_no_hybrid_groups`, `pq_require_handshake_failure_maps_pqrequired` (local rustls server with classic groups only). Generate test certificates with `rcgen`.
- Done when: tests pass; every handshake records a `CertCheck`, and the module header documents that callers MUST check `PinState::outcome()` before sending credentials.

## T-017 UI foundation: theme and widgets

- Wave M1 · Model: ferrolink-implementer · Depends: T-001
- Owns: `crates/ferrolink-ui/src/theme.rs`, `crates/ferrolink-ui/src/widgets/**`, `crates/ferrolink-ui/examples/gallery.rs`
- Goal: one consistent clean look so screens built in parallel match.
- Steps:
  1. `theme.rs`: `pub fn apply(ctx: &egui::Context, theme: Theme)` setting light/dark `Visuals` (follow system when `Theme::System` via `ctx.options(|o| o.theme_preference)`), spacing: item_spacing 8×6, button padding 10×6, rounding 6, base font size 14, heading 18. Constants: `pub const ACCENT`, `SUCCESS`, `WARNING`, `DANGER` as `egui::Color32` (one set for light, one for dark via `pub fn palette(dark: bool) -> Palette`).
  2. `widgets/`: 
     - `icon_button(ui, icon: &str, tooltip: &str) -> Response` (icons as Unicode symbols from egui's built-in fonts (`default_fonts` + `monochrome_emoji_fonts`): ★ ☆ ⟳ ✖ ✏ ⚙ + ⏏; no other icon, no icon font dependency, with a `has_glyph` test).
     - `star_toggle(ui, &mut bool) -> Response`.
     - `ToastQueue` with `push(text, Option<undo_label>)`, `show(ctx) -> Option<ToastAction>` (bottom-right, auto-hide after 6 s, Undo button).
     - `inline_bar(ui, kind: BarKind, text, buttons: &[&str]) -> Option<usize>` (BarKind Info/Warning/Error, coloured left border).
     - `section_header(ui, text)`, `muted_label(ui, text)`, `kbd_hint(ui, "Ctrl+K")` (shows Cmd on macOS via `cfg!(target_os = "macos")`).
     - `badge(ui, text, kind: BadgeKind)` (Neutral/Good/Warning).
  3. `examples/gallery.rs`: eframe app showing every widget in light and dark.
- Tests: `palette_contrast_ok` (text on background contrast ratio ≥ 4.5 for both palettes, compute WCAG luminance), `kbd_hint_platform_text`, `toast_expires_after_timeout` (inject time).
- Done when: `cargo run -p ferrolink-ui --example gallery` shows all widgets; tests pass.

## T-018 Display math

- Wave M1 · Model: ferrolink-implementer · Depends: T-001
- Owns: `crates/ferrolink-core/src/display.rs`
- Reads: Contract C4, 00-overview §5
- Steps: implement C4 exactly.
  - `initial_client_size`: first preset with `w + MARGIN <= area.width` and `h + TITLE_BAR + MARGIN <= area.height`; else the last preset.
  - `remote_size`: `(w * scale).floor()`, `(h * scale).floor()`, width rounded down to even, both clamped 200..=8192.
  - `default_remote_scale`: `scale * 100` to the nearest of 100,125,150,175,200 (ties go up).
  - `next_scale`: ±25 clamped.
  - `fit_rect`: uniform scale `min(cw/rw, ch/rh)`, centred.
  - `client_to_remote`: when `smart` false, the image is drawn 1:1 at the top-left (the remote size equals the client size in fit-window mode), so map directly and return None if outside; when true, invert `fit_rect`. Clamp to `rw-1`, `rh-1`.
- Tests: `notebook_1536x816_gets_1280x720`, `notebook_1280x672_gets_1024x576`, `desktop_2560x1400_gets_1920x1080`, `tiny_area_falls_back`, `remote_size_even_width`, `remote_size_clamped`, `default_scale_rounding` (1.0→100, 1.25→125, 1.3→125, 1.4→150, 2.5→200), `next_scale_clamps`, `fit_rect_letterbox`, `client_to_remote_smart_inverse` (proptest: map a remote point through fit_rect and back, error ≤ 1 px), `client_to_remote_outside_none`.
- Done when: tests pass; functions are pure.

## T-019 Keyboard: winit key → RDP scancode table

- Wave M1b · Model: ferrolink-implementer · Depends: T-001, S1 (confirms winit KeyCode as the source)
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Add `keymap::is_modifier`. Pause still maps to `None` here (it is sent as `InputEvent::Pause`).
- Owns: `crates/ferrolink-ui/src/session/keymap.rs`
- Steps:
  1. `pub fn scancode(code: winit::keyboard::KeyCode) -> Option<(u16, bool)>` returning PC/AT scan code set 1 make code and the "extended" (E0) flag. Cover: letters, digits, F1–F24, Escape, Tab, CapsLock, Shift L/R, Control L/R (R extended), Alt L/R (R extended), Super L/R (0x5B/0x5C extended), ContextMenu (0x5D ext), Space, Enter, Backspace, arrows (ext), Insert/Delete/Home/End/PageUp/PageDown (ext), Numpad 0–9, NumpadAdd/Subtract/Multiply/Divide (ext)/Decimal/Enter (ext), NumLock, ScrollLock, PrintScreen (0x37 ext), Pause (special: return None and document that the caller sends the Pause sequence), punctuation (Minus 0x0C, Equal 0x0D, BracketLeft 0x1A, BracketRight 0x1B, Backslash 0x2B, Semicolon 0x27, Quote 0x28, Backquote 0x29, Comma 0x33, Period 0x34, Slash 0x35), IntlBackslash (0x56), IntlRo (0x73), IntlYen (0x7D). F1–F10 = 0x3B–0x44, F11 0x57, F12 0x58, F13–F23 = 0x64–0x6E, F24 = 0x76. Japanese/Korean: KanaMode 0x70, Convert 0x79, NonConvert 0x7B, Lang1 (Hangul) 0xF2, Lang2 (Hanja) 0xF1.
  2. `pub fn keyboard_layout_klid() -> u32`: map the OS locale (`sys-locale`) to a KLID. Limitation (document it in the module header): the locale is not the active keyboard layout, so a German user with a US keyboard gets the German layout; the settings get a layout override in 1.0. Mapping: en-US 0x0409, en-GB 0x0809, de-DE 0x0407, de-CH 0x0807, fr-FR 0x040C, es-ES 0x040A, it-IT 0x0410, nl-NL 0x0413, else 0x0409.
  3. Use scancode mode for everything (the server applies its own layout). Document in the module header why (dead keys and AltGr work as on a physical keyboard). `InputEvent::Unicode` is not produced in MVP (reserved for IME input later).
- Tests: `letters_map`, `arrows_are_extended`, `right_ctrl_extended`, `numpad_enter_extended`, `intl_backslash_0x56`, `every_mapped_code_unique` (no two KeyCodes produce the same (code, ext) except documented aliases), `klid_defaults_to_us`.
- Done when: tests pass; table is a single `match` with one arm per key.

---

## T-020 Session engine: connect and active stage

- Wave M2 · Model: ferrolink-spike (Sonnet: IronRDP integration) · Depends: T-001, T-016, S1
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** IronRDP sends the user name in clear text before TLS; no password, hash or token may be sent before the certificate trust decision. Never format or derive `Debug` over IronRDP `Config` or `Credentials`. Follow the "Logging rules" in the notes. Hook stubs log the hook name only. Do the engine duties listed with the C8b signatures. Handle the admin session flag. The fake server in tests answers the X.224 request first.
- Owns: `crates/ferrolink-session/src/connect.rs`, `engine.rs`, `framebuffer.rs`, `channels.rs`, `lib.rs`, `api.rs` (bodies only), and the hook STUBS (signatures + log-only bodies) in `input.rs`, `clipboard.rs`, `resize.rs` per Contract C8b
- Reads: `docs/notes/S1.md` (copy its connect/TLS/active-stage code), Contract C7, C8, C8b
- Steps:
  1. `spawn_session`: create channels (`mpsc::unbounded_channel` for commands, `crossbeam_channel::unbounded` for events), framebuffer `Arc<Mutex<Framebuffer>>` sized `initial_size`, spawn `engine::run(cfg, cmd_rx, ev_tx, fb)` on `rt`. A private `emit(ev)` helper sends then calls `wake_ui()`.
  2. `connect.rs`: following S1 notes exactly: `Stage("dns")`/`Stage("tcp")` via `ferrolink_transport::connect_tcp` (timeout 10 s); build IronRDP connector config from `SessionConfig` (credentials, domain, desktop size, color depth 16/32, keyboard layout, client name, admin session flag); `Stage("tls")` TLS upgrade with `tls_client_config(cfg.cert_pin, settings.pq_policy)`; a handshake error goes through `map_handshake_error`. After TLS read `PinState::outcome()`: `ChainValid`/`PinMatched` → continue; `Untrusted` → emit `TrustRequired{cert, old_pin}` and wait for `SessionCommand::CertDecision` (other commands except `Disconnect` are ignored meanwhile): `Reject` → close, `Disconnected(CertRejected)`; `TrustOnce` → continue; `TrustAndPin` → emit `CertificatePinned(new pin)` and continue. If policy `Require` and `!tls_info.pq_hybrid` → `Disconnected(PqRequired)`. Nothing credential-related is sent before this point. `Stage("nla")` CredSSP; map auth errors to `AuthFailed(msg)`. Finish connection, emit `Connected{security, width, height}`.
  3. `engine.rs`: the active-stage loop with `tokio::select!` over (a) framed reads from the server → feed IronRDP active stage → on graphics update copy the decoded image region into `Framebuffer` (RGBA) and emit `FrameUpdated{dirty}` (coalesce: at most one emit per 8 ms, merging dirty rects into one bounding rect if more than 16); pointer updates → `PointerShape`/`PointerHidden`/`PointerDefault`; server disconnect/logoff → `Disconnected(..)`; (b) commands → `fn handle_command(..)` dispatching EVERY `SessionCommand` variant to the C8b hooks (`InputState::encode`, `ctrl_alt_del`, `release_all`, `ClipboardState::on_local_text`, `ClipboardState::set_enabled`, `Resizer::request`) and handling `Disconnect` (graceful shutdown) itself; the hook bodies stay log-only until T-021. Also handle server-driven reactivation (Deactivate-All → capability exchange → new size): reallocate the framebuffer and emit `Resized`; (c) a 5 s timer that emits `Rtt` if S1 shows how to measure it, otherwise skip.
  4. Never hold the framebuffer mutex across `.await`.
- Tests: `framebuffer_copy_region_rgba` (unit test of the copy helper with a synthetic image), `dirty_rect_coalescing`, `disconnect_command_ends_task` (use a local TCP listener that accepts and then closes → expect `Disconnected(Network|ServerClosed)`), `tcp_refused_emits_network_disconnect`, `untrusted_cert_waits_for_decision` (local rustls server with a self-signed cert: expect `TrustRequired`, send `Reject`, expect `Disconnected(CertRejected)` and that no CredSSP bytes were received), and `connect_xrdp` marked `#[ignore = "needs lab server"]`.
- Done when: tests pass. Manual: connects to the lab server and shows frames (steps in hand-off).
- **Pinned certificates (owner decision 2026-12-14):** if `cert_pin` is set and the presented certificate differs from it, send `TrustRequired` with `old_pin` and wait, even when the system trusts the certificate (compare the fingerprint yourself; the verifier reports it as `ChainValid`). Nothing with a password, hash or token is sent before the answer. Tests: trusted but different certificate asks; matching pin does not; `Reject` aborts.
- **Legacy servers (T-035):** when `legacy_security` is on and the server answers "only supports Standard RDP Security", reconnect with `PROTOCOL_RDP` through `ferrolink_transport::rdpsec`; otherwise fail with the new error. Never fall back silently.
- **From the T-035 review:** a network attacker can forge every "Standard RDP Security only" answer: never remember a host as legacy, never retry automatically, and require the T-023 confirmation on every connect. First fix `rdpsec` so that `handle.failure()` is set before the pipe closes (stream.rs, review finding 1). Gate the fuzz harness, `server_role` and the fixed test randoms behind `cfg(test)` or a feature (finding 4).
- **From the T-013 review:** `.rdp` keys `enablecredsspsupport`, `authentication level` and `negotiate security layer` stay in `extra_rdp` and are written back on export. Never act on any `extra_rdp` key when building the connection: security comes only from `ResolvedSettings`.

## T-022 Session window shell (winit + wgpu + egui overlay)

- Wave M2 · Model: ferrolink-spike (Sonnet: wgpu + raw winit) · Depends: T-001, T-018, T-019, S1
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Send `InputEvent::Pause`. No auto repeat for modifier keys. Never log key codes. No default macOS menu. Keep `default_fonts`.
- Owns: `crates/ferrolink-ui/src/session/window.rs`, `crates/ferrolink-ui/src/session/render.rs`, `crates/ferrolink-ui/examples/session_shell.rs`
- Reads: `docs/notes/S1.md` (window shell code), Contract C4
- Goal: a reusable window that renders a `Framebuffer` and an egui overlay, with fit-window, smart sizing and full screen. Data source is a trait so it can be tested with a fake.
- Steps:
  1. In `window.rs` define `pub trait FrameSource { fn framebuffer(&self) -> Arc<Mutex<Framebuffer>>; fn take_dirty(&mut self) -> Vec<Rect>; }` and `pub struct SessionWindow` (both `pub` + `#[doc(hidden)]`: the example and T-029 use them) with: winit window creation at `display::initial_client_size(work area of current monitor)`, `egui_winit::State`, `egui_wgpu::Renderer`, a `wgpu` texture for the remote image (`Rgba8Unorm`, NOT the sRGB variant: egui-wgpu renders to a non-sRGB surface, an sRGB texture would look too dark), and `render.rs` that draws the texture with a textured quad covering `fit_rect` (smart sizing) or 1:1 at top-left.
  2. Partial upload: for each dirty rect, copy rows from the framebuffer into a staging `Vec<u8>` and call `queue.write_texture` with the rect's origin/size. Recreate the texture when the remote size changes.
  3. Full screen toggle: `window.set_fullscreen(Some(Fullscreen::Borderless(None)))`/`None`, shortcut Ctrl+Alt+Enter (Cmd+Ctrl+F on macOS also).
  4. Expose callbacks for the controller (T-029): `on_resize(client_logical, scale)`, `on_input(Vec<InputEvent>)` (raw winit events converted with `keymap::scancode` and `display::client_to_remote`), `on_focus_lost` (send `ReleaseAllKeys`), `draw_overlay(&egui::Context)`. Keyboard and mouse events are NOT forwarded while egui wants them (`ctx.wants_keyboard_input()` / `ctx.wants_pointer_input()`, e.g. a dialog is open or the pointer is over the toolbar).
  5. Cursor: methods `set_remote_cursor(width, height, hotspot, rgba)` (winit custom cursor), `hide_cursor()`, `default_cursor()` for T-029 to call on `PointerShape` / `PointerHidden` / `PointerDefault`; `set_remote_size(w, h)` for `Resized`.
  5. Example `session_shell.rs`: animated test pattern (moving square, dirty rects only) to show the window works without a server.
- Tests: `staging_copy_rows` (copy helper for a dirty rect), `texture_resize_on_remote_size_change` (logic only, no GPU: track desired size), `input_conversion_maps_mouse_with_smart_sizing`.
- Done when: tests pass. Manual: the example runs on all three OSes at 60 fps with the moving square; resizing and full screen work.
- **Also (from reviews):** Use only built-in glyphs in the session window and call `theme::apply` on its egui context.
- **Platform conventions:** follow docs/design/ui-guidelines.md and use the T-034 widgets.

## T-024 Launcher (easy mode)

- Wave M2 · Model: ferrolink-implementer · Depends: T-001, T-010, T-011, T-012, T-017, T-025
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Take opened files at start and again when woken; start one process per file.
- Owns: `crates/ferrolink-ui/src/launcher/**`
- Reads: Contracts C2, C9; the steps below are the UX spec for easy mode
- Steps:
  1. `launcher::run(deps)`: eframe native window 480×600 logical, min 420×480, title "FerroLink". Apply theme. Poll `store.reload_if_changed()` every 2 s (use `ctx.request_repaint_after`).
  2. Layout top to bottom: quick-connect `TextEdit` with focus on start and placeholder "Server name or IP"; below it a dropdown list of matches from `store.find(text)` (max 8) plus, when no exact match, the row "Connect to ‹text›" first. Arrow keys move the highlight, Enter connects, Esc clears.
  3. Section "Favorites": connections with `favorite == true`, ordered by `state.favorites_order` then name; each row: name, host (muted), star toggle, click = connect, right-click menu (Connect, Connect as admin, Edit, Duplicate, Copy hostname, Delete).
  4. Section "Recent": `visible_recents(10)`, row shows name or host, relative time ("5 min ago"), and a red dot if the last result was not Connected.
  5. Bottom row: "+ New connection", "Settings" (opens the defaults page from T-025), shortcut hints.
  6. Connect action = spawn child process: `Command::new(&deps.exe).arg("--session").arg(id)` for saved connections; for an unsaved host spawn `exe /v:<host>` — the session process saves it only after a successful connect (T-029), so typos never pollute the list. Pass `--config <dir>` when the store is not at the default path. Child stdout/stderr → null. Reap children: move each `Child` into a thread that calls `wait()` (prevents zombie processes on Unix).
  7. "Connect as admin": spawn with `--session <id> --admin`.
  8. Delete: remove, push a toast with Undo. `ToastQueue::push` returns a `ToastId`: keep the removed connection keyed by it, re-upsert it on `ToastAction::Undo(id)`, and call `show` every frame. Icons only from the T-017 list.
  9. Shortcuts: Ctrl/Cmd+K focus, Enter, Shift+Enter (admin), Ctrl/Cmd+N (new, opens T-025 dialog), Ctrl/Cmd+E (edit selected), Ctrl/Cmd+D (favorite), Delete.
  10. Integrate the form dialog from T-025 through `crate::dialogs::connection_form::ConnectionForm` (call its `show` function; until T-025 merges, the stub `todo!()` must not be hit in tests).
- Tests: `quick_connect_filter_ranks_matches` (pure helper `rank_rows(query, store)`), `unsaved_host_spawns_v_arg`, `relative_time_formatting`, `spawn_args_for_saved_and_admin` (pure helper building the arg vector).
- Done when: launcher runs against a temp config dir with 20 sample connections; all shortcuts work; tests pass.
- **Platform conventions:** follow docs/design/ui-guidelines.md and use the T-034 widgets.

## T-025 Connection form and defaults page

- Wave M2 · Model: ferrolink-implementer · Depends: T-001, T-010, T-017, S1 (16-bit result)
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Set `SHOW_16BIT = false` until the Windows lab checks have run.
- Owns: `crates/ferrolink-ui/src/dialogs/connection_form.rs`, `crates/ferrolink-ui/src/dialogs/defaults_page.rs`, `crates/ferrolink-ui/src/dialogs/mod.rs`
- Reads: Contracts C1, C4; the steps below define the form and the defaults
- Steps:
  1. `pub struct ConnectionForm { pub open: bool, draft: Connection, mode: FormMode /* New | Edit(id) */, errors: Vec<String> }` with `pub fn new_with_defaults(defaults: &ResolvedSettings) -> Self`, `pub fn edit(conn: &Connection) -> Self`, `pub fn show(&mut self, ctx, defaults: &ResolvedSettings) -> Option<FormOutcome>` where `FormOutcome { Save(Connection), SaveAndConnect(Connection), Cancel }`.
  2. Fields: Host (required; validate: not empty, no spaces, optional `:port` parsed off into settings.port, IPv6 accepted in brackets), Name (auto-filled from host until the user edits it), Username + Domain, Admin session checkbox (label "Admin session (/admin)", tooltip "Bypasses RDS licensing and session broker redirection"), Display (Fit window / Full screen / 1920×1080 / 1600×900 / 1366×768 / 1280×720 / 1024×576 / Custom W×H), Color depth (32-bit, 16-bit low bandwidth; 16-bit row hidden when `const SHOW_16BIT: bool` is false — set from S1 notes), Remote scale (Follow system / 100…200 %), Smart sizing checkbox, Favorite star. "Advanced" collapsing header: port, clipboard (Off/Text), prompt for credentials. Gateway and PQ rows are shown disabled with "1.0" hint.
  3. Inheritance UI: each field shows its effective value; a field equal to the inherited value is stored as `None` (not overridden); an overridden field shows a small "reset" link that sets it back to `None`, and the muted text "inherited from Default" otherwise.
  4. Buttons: Cancel, Save, Save and connect (default, Enter key).
  5. `defaults_page.rs`: `pub struct DefaultsPage` editing a `ConnectionSettings` overrides object on top of `microsoft_rdp_direct()`, same widgets, button "Reset to Microsoft RDP direct", outcome `Save(ConnectionSettings)`.
- Tests: `host_validation`, `host_with_port_moves_port`, `equal_to_inherited_stored_as_none`, `reset_clears_override`, `name_follows_host_until_edited`.
- Done when: all form logic (validation, inheritance, name auto-fill) lives in pure functions covered by the tests above; the UI code only calls them. Do not modify the gallery example from T-017. A manual check happens through the launcher after T-024 merges.
- **Also (from reviews):** Icons only from the T-017 list.
- **Platform conventions:** follow docs/design/ui-guidelines.md and use the T-034 widgets.
- **Legacy servers (T-035):** per-connection switch "Allow old, insecure RDP security" under Advanced, off by default, with a one-line explanation.

## T-026 Binary: mode dispatch, logging, exit codes

- Wave M2 · Model: ferrolink-implementer · Depends: T-001, T-010, T-011, T-013, T-014, T-015
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** After the user's log filter always append `winit=warn,egui_winit=warn`, and add the `filter_fn` layer that drops everything below `warn` from those two crates (a more specific user directive would otherwise override the filter), with a test: at `trace`, typed keys must not reach the log. Set `rustls_platform_verifier=off`. Do not call `take_opened_files()` in `main()`: macOS delivers the files only once the event loop runs.
- Owns: `apps/ferrolink/src/**`, `apps/ferrolink/Cargo.toml` (dependencies only from the workspace), `apps/ferrolink/tests/cli.rs`
- Steps:
  1. `main()`: `let args = std::env::args_os().skip(1)`; `ferrolink_cli::parse(args)`; on error print `ferrolink: <error>` + "Run 'ferrolink /?' for help." to stderr and exit with `exit_code()`. If the result is `Launcher` and `ferrolink_ui::os_integration::take_opened_files()` returns files (macOS double-click), treat the first file as `Connect(RdpFile)` instead.
  2. Print `warnings` to stderr (prefix `warning: `).
  3. Logging (`logging.rs`): `tracing_subscriber` with `EnvFilter` (from `--log-level`, else `FERROLINK_LOG`, else settings `log_level`, else `info`), writing to a non-rolling `tracing_appender` file `<config dir>/logs/ferrolink-<YYYY-MM-DD>-<pid>.log` (+ stderr when stderr is a terminal). At startup delete `ferrolink-*.log` files whose modification time is older than 7 days. Secret safety comes from types (`Debug` redaction) and the canary test T-031; the `winit`/`egui_winit` cap above is also required, because those crates log typed keys.
  4. Store: `StorePaths::in_dir(config_dir)` when `--config`, else `default_for_user()`; `/public` → `Store::open_read_only` and `MemoryStore`.
  5. Dispatch:
     - `Launcher` → `ferrolink_ui::run_launcher`.
     - `Connect(args)` → resolve the target into a `Connection` (`Host`: `find_exact` or `Connection::new` — not saved until the session succeeds; `RdpFile`: `rdpfile::to_connection`, print its warnings, then if a saved connection with the same host and port exists reuse its `id` and `cert_pin` (so pins and recents match across launches of the same file); `RdpFileWithHost`: same then replace host/port; `Saved(name)`: `find_exact` else exit 2 "no saved connection named …"; `SessionId`: `get` else exit 2), apply `args.overrides` on top of `conn.settings` (override fields that are `Some`), resolve settings, then `run_session_window`. Exit with its code.
     - `Edit(path)` → `run_edit_dialog`. `ListMonitors` → print `list_monitors()` like mstsc `/l` (id, primary marker, geometry). `Help(text)` → print, exit 0. `Version` → `ferrolink <version>`.
  6. `panic.rs`: panic hook that logs the panic (no payload values that could contain secrets — log location + message only) and shows a native message box via `rfd::MessageDialog` when not run from a terminal.
- Tests (`tests/cli.rs` with `assert_cmd`, all with `--config <tempdir>`): `help_exits_0`, `version_prints`, `unknown_option_exits_2`, `gateway_exits_5`, `missing_saved_exits_2`, `log_file_created_per_process`, `old_logs_pruned`, `two_instances_two_log_files`; unit test `rdp_file_reuses_saved_identity`.
- Done when: tests pass.
- **Also (from reviews):** Icons only from the T-017 list. Add `rustls_platform_verifier=off` to the log filter.

---

## T-021 Session engine: input, clipboard, resize, Ctrl+Alt+Del

- Wave M3 · Model: ferrolink-spike (Sonnet: IronRDP channels) · Depends: T-020
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Device scale: below 140 → 100, below 180 → 140, else 180 (so 125 → 100 and 175 → 140). Resize: debounce and retry with backoff, because xrdp drops requests sent during login. `ctrl_alt_del` takes `&mut self`. Cap clipboard text in both directions; announce the clipboard at connect; convert CRLF as the notes describe.
- Owns: bodies of the hooks in `crates/ferrolink-session/src/input.rs`, `clipboard.rs`, `resize.rs` (signatures fixed by T-020; `engine.rs` and `channels.rs` are not yours)
- Reads: `docs/notes/S1.md` (input, clipboard, display control sections)
- Steps:
  1. `input.rs`: convert `InputEvent` batches to IronRDP fast-path input events exactly as in S1 notes; keep a set of pressed scancodes; `ReleaseAllKeys` sends key-up for all pressed keys. `SendCtrlAltDel` = Ctrl down, Alt down, Delete (0x53, extended) down, then ups in reverse order.
  2. `clipboard.rs`: `backend()` returns the clipboard backend when `settings.clipboard != Off` (T-020's `channels::register_all` registers it); `ClipboardLocalText(t)` announces the format list to the server; respond to server data requests with UTF-16 text; server format announcements → request text → emit `RemoteClipboardText`. `SetClipboardEnabled(false)` stops both directions (ignore requests, do not emit). Cap text at 4 MiB.
  3. `resize.rs`: on `Resize{w,h,scale}` debounce 300 ms; if display control is available send a monitor layout with the new size, `DesktopScaleFactor = scale` (100–500) and `DeviceScaleFactor` mapped per S1 notes (only 100, 140 or 180 allowed: below 140 → 100, 140–179 → 140, 180+ → 180); otherwise do nothing (the UI uses smart sizing then). The engine (T-020) emits `Resized` and reallocates the framebuffer when the server reactivates.
- Tests: `ctrl_alt_del_sequence_order`, `release_all_sends_ups_for_pressed`, `clipboard_disabled_drops_remote_text`, `clipboard_caps_size`, `resize_debounce_coalesces` (use `tokio::time::pause`).
- Done when: tests pass. Manual (lab server): typing (US and DE layouts), mouse, wheel, Ctrl+Alt+Del, copy/paste text both ways and live resize work.

## T-023 Session overlay: toolbar, certificate dialog, credential prompt, save bar

- Wave M3 · Model: ferrolink-implementer · Depends: T-017, T-022
- Owns: `crates/ferrolink-ui/src/session/overlay.rs`, `cert_dialog.rs`, `credential_prompt.rs`, `save_bar.rs`, `crates/ferrolink-ui/examples/overlay_demo.rs`
- Reads: Contracts C8, C8b; the steps below define the dialogs and the session window
- Goal: pure egui UI pieces with explicit inputs/outputs; T-029 wires them.
- Steps:
  1. `overlay.rs`: `pub struct Toolbar { pub visible: bool, ... }`, `pub fn show(&mut self, ctx, info: &ToolbarInfo) -> Option<ToolbarAction>`; `ToolbarInfo { title, host, security: Option<SecurityInfo>, rtt: Option<Duration>, clipboard_on, fullscreen, smart_sizing, scale_percent }`; actions: `CtrlAltDel, ToggleClipboard, ToggleFullscreen, ToggleSmartSizing, ScaleUp, ScaleDown, Disconnect, ShowSecurityDetails`. Auto-hide in full screen: show when the mouse is within 4 px of the top edge, hide 1.5 s after it leaves. Security badge text: "TLS 1.3 · PQ hybrid" (Good), "TLS 1.3" (Neutral), "TLS 1.2" (Warning).
  2. `cert_dialog.rs`: modal `pub fn show(ctx, cert: &PresentedCert, old_pin: Option<&CertPin>) -> Option<TrustDecision>`. First time: subject, issuer, expiry, SHA-256 in groups of 4, buttons "Trust and remember" (TrustAndPin), "Connect once" (TrustOnce), "Cancel" (Reject). Pin changed: red warning header "The certificate for this server changed", old vs new fingerprint side by side, default button Cancel.
  3. `credential_prompt.rs`: `pub struct CredentialPrompt { user: String, domain: String, password: String (zeroize on drop and after submit) }`; `show(ctx, host, error: Option<&str>) -> Option<PromptOutcome>`; `PromptOutcome::Submit(Credentials) | Cancel`. Password field masked; Enter submits; focus on password if user is pre-filled.
  4. `save_bar.rs`: `show(ui, host) -> Option<SaveChoice>`: "Save credentials for ‹host›?" [Save] [Not now] [Never for this host].
- Tests: `badge_text_variants`, `fingerprint_grouping`, `prompt_zeroizes_password_after_submit`, `toolbar_autohide_timing` (inject time).
- Done when: tests pass; `examples/session_shell.rs` is NOT changed; add `examples/overlay_demo.rs` showing all four pieces (owned by you).
- **Also (from reviews):** The certificate subject and issuer come unfiltered from the server: strip control, newline and bidirectional-override characters before showing them, with a test. Icons only from the T-017 list.
- **Platform conventions:** follow docs/design/ui-guidelines.md and use the T-034 widgets.
- **Pinned certificates (owner decision 2026-12-14):** the "certificate changed" dialog also appears for a system-trusted certificate; say there whether the system trusts the new one (`cert.chain_valid`). Default stays Cancel.
- **Legacy servers (T-035):** warning before any credential is sent on a legacy connection: the server cannot be verified and the password may be read on the network; buttons "Connect anyway" (destructive style, not default) and "Cancel"; link to docs/help/server-without-tls.md.
- **From the T-035 review:** the legacy warning appears on every connect, never "remember my choice".

## T-027 OS integration: .rdp file association

- Wave M3 · Model: ferrolink-implementer · Depends: T-026
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Also owns `crates/ferrolink-ui/src/platform/macos.rs` (second `unsafe` module, approved by the owner). Use `install_open_handler` and a non-blocking `take_opened_files()`; there is no 300 ms wait.
- Owns: `crates/ferrolink-ui/src/os_integration.rs`, `packaging/macos/Info.plist`, `packaging/linux/ferrolink.desktop`, `packaging/linux/ferrolink-mime.xml`, `packaging/windows/register-rdp.md`
- Steps:
  1. Fill `platform/macos.rs` (with `#![allow(unsafe_code)]`). macOS `Info.plist`: `CFBundleDocumentTypes` for extension `rdp` (role Viewer), UTI `com.microsoft.rdp`. Implement `os_integration::take_opened_files()` exactly as S1 notes (question 11) describe, collecting files from the "open documents" Apple event without blocking. T-024 and T-029 call this function; on other OSes it returns an empty Vec.
  2. Linux: `.desktop` file with `Exec=ferrolink %f`, `MimeType=application/x-rdp;`, and the MIME XML for `*.rdp`.
  3. Windows: document (`register-rdp.md`) the per-user registry keys under `HKCU\Software\Classes\.rdp` and `FerroLink.rdp\shell\open\command` = `"<path>\ferrolink.exe" "%1"`; the installer (T-032) writes them. Offer `ferrolink --register-rdp` later (not MVP).
- Tests: `desktop_file_valid` (parse keys), `plist_has_rdp_type` (parse with `plist` crate, dev-dep).
- Done when: tests pass. Manual: double-clicking a .rdp on each OS opens a FerroLink session window.

## T-028 /edit dialog and /l monitor list

- Wave M3 · Model: ferrolink-implementer · Depends: T-013, T-025
- Owns: `crates/ferrolink-ui/src/dialogs/edit_rdp.rs`, `crates/ferrolink-ui/src/monitors.rs`
- Steps:
  1. `edit_rdp::run(store, path)`: read the file with `RdpFile::read` → `to_connection` → open an eframe window with `ConnectionForm::edit`; on Save write back with `from_connection` (keeping `extra_rdp`), on "Save and connect" also spawn `current_exe <path>`. Show import warnings in an inline bar.
  2. `monitors::list()`: create a hidden winit event loop just long enough to read `available_monitors()` and `primary_monitor()`; ids 0..n in that order; scale from `scale_factor()`.
- Tests: `edit_roundtrip_preserves_unknown_keys` (pure helper `apply_form_to_rdp(original: &RdpFile, conn: &Connection) -> RdpFile`), `monitor_info_formatting`.
- Done when: tests pass. Manual: `ferrolink /edit x.rdp` edits and saves a file that mstsc still opens.

---

## T-029 Session controller: wire window, session, store and secrets

- Wave M4 · Model: ferrolink-spike (Sonnet: state machine across threads) · Depends: T-015, T-019, T-020, T-021, T-022, T-023, T-026
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Set `require_nla: true`. Handle `ResizeAvailable`. Take opened files when woken.
- Owns: `crates/ferrolink-ui/src/session/controller.rs`, `crates/ferrolink-ui/src/session/mod.rs`, `crates/ferrolink-ui/src/session/testing.rs` (`#[doc(hidden)] pub mod testing` with a fake session event stream, used by T-031)
- Reads: Contracts C2, C6, C7, C8; the steps below define the credential and certificate flows
- Steps:
  1. `session::run_window(deps)` creates a tokio multi-thread runtime (2 workers), the `SessionWindow` (T-022), and a `Controller` state machine: `NeedCredentials → Connecting → CertPrompt → Connected → Disconnected`.
  2. Credentials: use stored credentials if and only if `!settings.prompt_for_credentials && !public_mode` and the secret store has `SecretKey::Connection(id)` (or the connection's profile key). Otherwise show `CredentialPrompt` pre-filled with `settings.username`/`domain`.
  2b. Build `SessionConfig`: host/port from the connection; `client_name` = `gethostname()` truncated to 15 chars; `initial_size` = `display::remote_size(client logical size, window scale factor)`; `scale_percent` = `settings.remote_scale_percent` or `display::default_remote_scale(scale factor)`; `keyboard_layout` = `keymap::keyboard_layout_klid()`; `wake_ui` = winit `EventLoopProxy::send_event(Wake)`.
  3. Trust: on `SessionEvent::TrustRequired{cert, old_pin}` show `cert_dialog`; send the answer as `SessionCommand::CertDecision`. Nothing blocks.
  4. On `CertificatePinned(pin)` → keep it in the controller (`pending_pin`); apply it with `store.set_cert_pin(id, Some(pin))` after the connection exists in the store (step 5), skip in public mode.
  5. On `Connected`: if the connection was unsaved (created from a bare host or .rdp by the CLI), upsert it now; then apply `pending_pin`; record recent `Connected`; if credentials came from the prompt and the host is not in `never_save_hosts` and not public mode → show `save_bar`; Save → `secrets.set`; Never → `add_never_save_host`.
  5b. Other events: `FrameUpdated` → window dirty rects; `Resized` → `window.set_remote_size`; `PointerShape`/`PointerHidden`/`PointerDefault` → window cursor methods (T-022); `Rtt` → toolbar.
  6. On `Disconnected(AuthFailed)`: record recent AuthFailed; if credentials came from the store, show the prompt with the error "Saved credentials were rejected" and offer to update on success; else re-prompt with the error. Other reasons: show an inline bar with the reason and a "Reconnect" button; window title "Disconnected — ‹name›".
  7. Exit code when the window closes: 0 after a normal session, 3 auth failed (gave up), 4 network/TLS, 6 cert rejected.
  8. Toolbar actions map to `SessionCommand`s; scale up/down computes `next_scale` and sends `Resize`; smart sizing toggles rendering only. Clipboard: on local clipboard change (poll `arboard` every 500 ms while focused) send `ClipboardLocalText`; on `RemoteClipboardText` set the local clipboard.
  9. Window title: "‹name› — FerroLink" (+ " (admin)" when admin session).
- Tests: controller state machine as pure logic with a fake session event stream: `prompt_when_no_stored_creds`, `prompt_flag_forces_prompt`, `stored_creds_used_without_prompt`, `save_bar_after_success_only`, `never_save_respected`, `public_mode_persists_nothing`, `auth_failed_with_stored_creds_reprompts`, `exit_codes_by_reason`, `unsaved_host_saved_after_connect`, `pin_applied_after_upsert`, `trust_required_sends_decision`.
- Done when: tests pass. Manual (lab server): first connect prompts, save works, second connect is instant; certificate change warning appears after swapping the server cert.
- **Pinned certificates (owner decision 2026-12-14):** "Trust and remember" replaces the old pin, so a renewed certificate asks only once; "Connect once" keeps the old pin.

## T-030 Integration tests and lab guide

- Wave M4 · Model: ferrolink-implementer · Depends: T-020, T-021
- **From spike S1 (overrides the steps below; details in docs/notes/S1.md):** Set `require_nla: false` (xrdp has no NLA, so this test cannot cover NLA). Run xrdp as job steps, not as a service. `XRDP_XEV=1` only to check input. Add the commands of question 6 to `docs/testing/lab.md`.
- Owns: `crates/ferrolink-session/tests/xrdp.rs`, `.github/workflows/integration.yml`, `docs/testing/lab.md`
- Steps:
  1. `integration.yml`: Linux job that starts the xrdp container from S1 notes as a service, then runs `cargo test -p ferrolink-session --test xrdp -- --ignored`.
  2. `tests/xrdp.rs`: connect with test credentials from env vars, wait for `Connected` and at least one `FrameUpdated` within 20 s, type a key, resize to 1024×576, disconnect, expect `Disconnected(User)`.
  3. `docs/testing/lab.md`: the manual matrix — client OS (macOS, Windows, Linux X11, Linux Wayland) × server (2016, 2019, 2022, 2025, Windows 11) × checks (connect, NLA, admin session, 32/16-bit, keyboard US/DE, clipboard, resize, scale, full screen, cert change warning). A table to fill in, with how to prepare each server (enable RDP, NLA, self-signed cert swap with PowerShell).
- Done when: `cargo test -p ferrolink-session --test xrdp -- --ignored` passes locally against the container (command in hand-off). Manual: the workflow passes on GitHub Actions.
- **From the T-035 review:** run `spikes/s8/xrdp/run-tests.sh none low medium high`; add a nightly job for the fuzz target in `crates/ferrolink-transport/fuzz` (needs `libfuzzer-sys`, owner decision).

## T-031 Secret-leak test

- Wave M4 · Model: ferrolink-implementer · Depends: T-026, T-029
- Owns: `apps/ferrolink/tests/no_secret_leak.rs`
- Steps: run the session controller with the fake session from `ferrolink_ui::session::testing` (T-029) using password `S3cr3t-Canary-91f2`; trigger auth failure, success, save; then scan every file under the temp config dir (logs, toml) and the captured stderr for the canary string, in UTF-8 and UTF-16LE.
- Tests: `canary_never_written`.
- Done when: test passes in CI.

## T-032 Unsigned release builds

- Wave M4 · Model: ferrolink-implementer · Depends: T-026, T-027
- Owns: `dist-workspace.toml` (cargo-dist's separate config file; if cargo-dist insists on `[workspace.metadata.dist]` in the root Cargo.toml, set Status blocked and give the exact section for the coordinator to paste), `.github/workflows/release.yml`, `packaging/windows/**` (except register-rdp.md), `packaging/macos/build-app.sh`
- Steps: configure `cargo-dist` for targets x86_64/aarch64 Windows, macOS (universal or both), Linux x86_64 (tar.gz + .deb); Windows MSI writes the .rdp association keys from T-027 docs (per-user); macOS script builds `FerroLink.app` with the Info.plist from T-027 (unsigned, ad-hoc `codesign -s -`); release workflow on tag `v*`.
- Done when: `cargo dist plan` (or the cargo-dist equivalent) lists all targets without errors. Manual: a test tag produces artifacts for all targets; installing each opens the launcher.
- **Legal:** every release archive contains `LICENSE`, `THIRD-PARTY-NOTICES.md` and the full licence texts of all bundled crates and fonts.

## T-033 MVP acceptance run

- Wave M4 (last) · Model: ferrolink-spike (Sonnet) · Depends: all MVP tasks
- Owns: `docs/reviews/T-033.md`
- Steps: execute every "Done when" item of tasks T-000 to T-032 plus the CLI table from 00-overview §4 on the lab matrix; record pass/fail with evidence; for every failure, write a proposed follow-up task (id T-1xx, same format as this file) in the review file. The coordinator copies approved ones into this file.
- Done when: every acceptance item is pass, or has a follow-up task the user agreed to defer.
