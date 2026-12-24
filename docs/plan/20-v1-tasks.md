# 20 — 1.0 tasks

1.0 goal: FerroLink replaces mRemoteNG for daily sysadmin work. It adds a folder tree with inheritance, credential profiles, tabs, gateways and proxies, file transfer, audio, an SSH terminal, PQ policy, imports, signed installers and auto-update.

Same task format as `10-mvp-tasks.md`. All 1.0 work starts after T-033 (MVP acceptance) is merged.

Wave summary: V0 (S2, S3, S4, S6, S7 → C-1) → V1 (V-010 … V-025, parallel) → V2 (V-030 … V-034, V-036) → V3 (V-040, V-041 → V-035 alone → V-042). The **Depends** line of each task is authoritative. Manual Done-when items follow AGENTS.md §5.

---

## C-1 Contract extension for 1.0

- Wave V0 (after the spikes) · Model: ferrolink-spike (Sonnet) · Depends: T-033, S2, S3, S6, S7
- **Milestone 1 (owner decision 2026-12-22):** the folder, tag and import parts of this task are done in `02-contracts.md`, section "1.0, milestone 1". Schema stays 1 (no v2 migration; item 1's `schema_version` 2 and `bulk_update` are dropped for now). Expanded folders are stored in `state.toml` (`StateFile::expanded_folders`), not in `AppSettings.tree_expanded` (item 9). The remaining items (session, term, vault, hooks) stay for later milestones. Milestone 1 has no dependency on T-033 or the spikes S2 to S7.
- Owns: `docs/plan/02-contracts.md`, `crates/ferrolink-core/src/model.rs` (types only), `crates/*/src/api.rs` (types/signatures only), `crates/*/Cargo.toml`, new crates' skeletons `crates/ferrolink-term`, `crates/ferrolink-import`, `crates/ferrolink-vault`, and the hook stubs listed in item 8
- Carried over from T-001: `russh` is in no crate because it did not resolve with `ironrdp` 0.17. Resolve this and add it to the transport and term crates; V-017 and V-024 depend on it.
- Goal: freeze the 1.0 interfaces before parallel work, as T-001 did for MVP, using what the spikes found. Also update any V-task text the spikes made wrong.
- Add to 02-contracts.md and as compiling stubs:
  1. **C2 additions** (Store): `schema_version` 2; `upsert_folder(Folder)`, `delete_folder(id, mode: DeleteFolderMode /* MoveChildrenToParent | DeleteChildren */) -> Result<Vec<ConnectionId>>`, `move_connection(id, folder: Option<FolderId>)`, `bulk_update(ids: &[ConnectionId], patch: ConnectionSettings)` (sets every `Some` field of the patch), `set_tags(id, Vec<String>)`, `folder_path(id) -> String` ("Datacenter/Web"), `find_by_path(&str) -> Option<&Connection>`; migration v1 → v2 (no data change, version bump).
  2. **C6 additions** (secrets): `pub fn credentials_for(conn: &Connection, folders: &[Folder], store: &dyn SecretStore) -> Result<Option<(SecretKey, Credentials)>, SecretError>` — order: `Connection(id)`, then the connection's profile, then nearest folder's profile.
  3. **C8 additions** (session): `SessionConfig` gains `gateway_credentials: Option<Credentials>`, `ssh_jump_credentials: Option<Credentials>`, `redirect_folder: Option<(String /*share name*/, PathBuf)>`, `audio: bool`, `kdc_proxy_url: Option<String>`; `SessionEvent` gains `FileTransfer { name: String, done: u64, total: u64 }`, `AudioState(bool)`; `SessionCommand` gains `PasteFiles(Vec<PathBuf>)`.
  4. **C10 `ferrolink-term::api`**: `TermConfig { host, port, username, auth: TermAuth /* Password(SecretString) | Agent | KeyFile(PathBuf) */, known_hosts: PathBuf, cols: u16, rows: u16, wake_ui }`, `TermCommand { Input(Vec<u8>), Resize{cols, rows}, Close }`, `TermEvent { Connected, HostKeyUnknown { fingerprint: String, respond: std::sync::mpsc::Sender<bool> }, HostKeyChanged { old: String, new: String }, Output, Closed(String) }`, `TermHandle { commands, events, grid: Arc<Mutex<TermGrid>> }`, `spawn_term(cfg, rt) -> TermHandle`; `TermGrid` exposes `cells(&self) -> impl Iterator<Item = (row, col, char, fg, bg, flags)>` and `cursor()`.
  5. **C11 `ferrolink-import::api`**: `ImportSource { MRemoteNg { path, password: Option<SecretString> }, RdcMan { path }, RdpFiles(Vec<PathBuf>) }`, `ImportPlan { folders: Vec<Folder>, connections: Vec<Connection>, credentials: Vec<(ConnectionId, Credentials)>, warnings: Vec<String> }`, `fn plan_import(src: &ImportSource) -> Result<ImportPlan, ImportError>`, `fn apply_import(plan: ImportPlan, store: &mut Store, secrets: &dyn SecretStore, under: Option<FolderId>) -> Result<ImportSummary, ImportError>`.
  6. **C12 `ferrolink-vault::api`**: `VaultStore` implementing `SecretStore`; `VaultStore::create(path, master: &SecretString)`, `VaultStore::unlock(path, master)`, `is_locked()`, `lock()`, `change_master(old, new)`; file format documented in V-012.
  7. **C9 additions** (ui): `run_workspace(deps: WorkspaceDeps) -> anyhow::Result<i32>` (tabbed process), `LaunchMode::Workspace` in C5 and CLI flag `--workspace`; `ui::workspace::deliver_or_spawn(exe: &Path, args: &[OsString]) -> io::Result<()>` (stub; V-031 fills it, the launcher calls it); `ui::terminal::open(conn: &Connection, ...)` (stub; V-033 fills it); `ToolbarAction::OpenTerminal`.
  8. **Session hook stubs** (same pattern as C8b, log-only bodies, call sites wired now): `auth.rs` `select_mechanism(..)`, `gateway.rs` `open_path(..) -> stream`, `clipboard_files.rs`, `drive/mod.rs`, `audio.rs`, plus their lines in `channels::register_all` and `handle_command` (`PasteFiles`). `connect.rs` calls `gateway::open_path` and `auth::select_mechanism` from now on.
  9. **Missing variants and fields** the V-tasks need: `StoreError::Invalid(String)`; `TransportError::{Proxy(String), HostKeyChanged { host: String }, Gateway(String)}`; `HostKeyCallback = Arc<dyn Fn(&str /*host*/, &str /*fingerprint*/) -> bool + Send + Sync>` for SSH; `SessionEvent::RemoteFilesReady(Vec<PathBuf>)`; `ConnectionSettings.require_kerberos: Option<bool>` (+ `ResolvedSettings.require_kerberos: bool`, default false); `ConnectionSettings.keyboard_layout: Option<u32>` override; `AppSettings.tree_expanded: Vec<FolderId>`; import dispatch stubs `mremoteng::plan(..)`, `rdcman::plan(..)`, `rdpbatch::plan(..)`.
  10. **Vault in a multi-process app**: CLI flag `--vault-key-stdin` (C5). The launcher, once unlocked, spawns session children with this flag and writes the 32-byte derived key to the child's stdin, then closes it; a session started from the command line prompts for the master password itself.
- Done when: workspace compiles with stubs; 02-contracts.md updated with a "1.0" section; every V-task below still matches the signatures (fix the task text if not).

## S2 Spike: clipboard files and drive redirection

- Wave V0 · Model: ferrolink-spike · Depends: T-033 · Owns: `spikes/s2/**`, `docs/notes/S2.md`
- Questions: Does IronRDP's clipboard crate support file lists (FileGroupDescriptorW + file contents requests) in both directions? Does its device redirection crate support a file-system device (drive) for `\\tsclient\<name>`, or only smart cards? If missing, estimate the work to implement MS-RDPEFS drive redirection (IRP_MJ_CREATE/READ/WRITE/QUERY_DIRECTORY/…) on top of the channel and list which IRPs are needed for Explorer copy-in/copy-out. Measure 1 GB transfer time on a LAN.
- Done when: notes answer each question with code; recommend whether V-021 is "use IronRDP" or "implement minimal MS-RDPEFS" and size it.

## S3 Spike: post-quantum TLS against Windows

- Wave V0 · Model: ferrolink-spike · Depends: T-033 · Owns: `spikes/s3/**`, `docs/notes/S3.md`
- Questions: With ML-KEM groups enabled on Windows Server 2025 (and Windows 11 24H2+), which groups does Schannel offer/accept? Does the RDP listener (TermService) negotiate TLS 1.3 at all, and with the hybrid group? Does an RD Gateway (HTTPS) negotiate it? Which of those groups does rustls + aws-lc-rs support (X25519MLKEM768, SecP256r1MLKEM768, SecP384r1MLKEM1024)? Document the PowerShell/registry steps to enable the groups on the server.
- Done when: a table server × path (direct RDP, gateway) × negotiated version/group, plus the exact rustls config code for each policy.

## S4 Spike: high-resolution performance

- Wave V0 · Model: ferrolink-spike · Depends: T-033 · Owns: `spikes/s4/**`, `docs/notes/S4.md`
- Questions: CPU and frame rate at 1920×1080, 2560×1440, 3840×2160 with RemoteFX/progressive codecs while scrolling a browser and playing a video; memory per session; is the texture upload a bottleneck? Status of AVC/H.264 support in IronRDP upstream and options (openh264 crate, platform decoders). Multi-monitor: what a 2-monitor layout via display control needs.
- Done when: measurements table and a recommendation (ship as is / optimize X / defer AVC).

## S6 Spike: Kerberos, KDC proxy and RD Gateway

- Wave V0 · Model: ferrolink-spike · Depends: T-033 · Owns: `spikes/s6/**`, `docs/notes/S6.md`
- Questions: How to run CredSSP with Kerberos from a non-domain macOS/Linux client via IronRDP/sspi (KDC discovery by DNS SRV, or a KDC proxy URL /KdcProxy on the RD Gateway)? How to use IronRDP's MS-TSGU transport: HTTP vs RPC-over-HTTP, websocket transport, gateway auth (NTLM/Kerberos), separate gateway credentials, gateway messages (consent/service messages). Test against an RD Gateway on Server 2022 and 2025.
- Done when: working spike for Kerberos direct, Kerberos via KDC proxy, and RD Gateway; code snippets for V-018 and V-019.

## S7 Spike: tabs, multi-session process and keyboard grab

- Wave V0 · Model: ferrolink-spike · Depends: T-033 · Owns: `spikes/s7/**`, `docs/notes/S7.md`
- Questions: Best structure for one winit window hosting N sessions in tabs (one wgpu texture per session, only the active one rendered, inactive sessions keep decoding but skip uploads). Keyboard grab per OS: Windows low-level keyboard hook (`SetWindowsHookExW(WH_KEYBOARD_LL)`) via the `windows` crate (requires `unsafe` in one file), macOS (`CGEventTap` needs accessibility permission; what works without it), Linux X11 (`XGrabKeyboard`) and Wayland (keyboard-shortcuts-inhibit protocol via winit?). Which shortcuts must always stay local (switch tab, leave full screen).
- Done when: notes with the recommended architecture for V-031 and the per-OS grab code for V-025, naming exactly which file may use `unsafe`.

---

## V-010 Store: folders, tags, bulk edit, schema v2

- Wave V1 · Model: implementer · Depends: C-1
- **Milestone 1 status (2026-12-22):** built, not accepted by hand.
- **Milestone 1 (owner decision 2026-12-22):** done without bulk edit (`bulk_update_sets_only_some_fields` is not part of it). Schema stays 1: no migration, so `v1_file_migrates_on_write` is replaced by `schema_version_stays_1`. `concurrent_folder_and_connection_writes` is covered by `two_stores_write_folders_and_connections`. Expanded folders go to `state.toml` (`expanded_folders_survive_reopen`). Tests are in `crates/ferrolink-core/tests/store_folders.rs`. No dependency on T-033 or the spikes.
- Owns: `crates/ferrolink-core/src/store/mod.rs`, `crates/ferrolink-core/src/store/folders.rs`, `crates/ferrolink-core/tests/store_folders.rs`
- Steps: implement C-1 Store additions with the same lock → re-read → apply → atomic write pattern. `delete_folder` with `MoveChildrenToParent` re-parents sub-folders and connections; with `DeleteChildren` deletes the subtree and returns the deleted connection ids (caller deletes their secrets). Reject cycles in `upsert_folder` (a folder cannot become its own descendant) with `StoreError::Invalid`. `folder_path` joins names with `/`; `find_by_path` matches case-insensitively, last segment = connection name. Migration: reading schema 1 works; the next write writes 2.
- Tests: `folder_cycle_rejected`, `delete_folder_moves_children`, `delete_folder_deletes_subtree`, `bulk_update_sets_only_some_fields`, `folder_path_and_find_by_path`, `v1_file_migrates_on_write`, `concurrent_folder_and_connection_writes`.
- Done when: tests pass; MVP store tests still pass.

## V-011 Credential profiles chain

- Wave V1 · Model: implementer · Depends: C-1
- Owns: `crates/ferrolink-secrets/src/chain.rs`
- Steps: implement `credentials_for` (C-1 C6 additions). Folder walk uses the same cycle guard as `resolve` (max 32 levels).
- Tests: `connection_key_wins`, `profile_used_when_no_connection_secret`, `nearest_folder_profile_used`, `none_when_nothing_stored`.
- Done when: tests pass with `MemoryStore`.

## V-012 Encrypted vault

- Wave V1 · Model: ferrolink-spike (Sonnet: cryptography) · Depends: C-1
- Owns: `crates/ferrolink-vault/**`
- Steps:
  1. File `vault.fvault`: magic `FLVAULT1`, header JSON `{ "kdf": "argon2id", "m_kib": 65536, "t": 3, "p": 1, "salt": base64(16 bytes) }`, then `nonce (24 bytes) || XChaCha20-Poly1305 ciphertext` of a JSON map account → `{username, domain, password}`. Header bytes are the AEAD associated data.
  2. Key = Argon2id(master, salt) 32 bytes, held in `zeroize::Zeroizing`. Header parameters are validated before use (m_kib 8,192–1,048,576, t 1–10, p 1–4), otherwise "invalid vault header" — a tampered header must not make unlock hang. `VaultStore::from_key(path, key)` supports the `--vault-key-stdin` hand-off (C-1 item 10). `unlock` decrypts into memory; every `set`/`delete` re-encrypts with a fresh nonce and writes atomically (temp + rename) under a lock file.
  3. Wrong password → `SecretError::Backend("wrong master password")`, no timing difference beyond the AEAD check.
  4. `lock()` drops the key and the map (zeroized).
- Tests: `create_unlock_roundtrip`, `wrong_password_fails`, `tampered_file_fails`, `excessive_kdf_params_rejected`, `from_key_opens`, `nonce_changes_each_write`, `change_master_reencrypts`, `locked_store_returns_unavailable`.
- Done when: tests pass; no plaintext secret ever touches disk (test writes a canary and scans the file bytes).

## V-013 Import mRemoteNG confCons.xml

- Wave V1 · Model: ferrolink-spike (Sonnet: reverse-engineered format and crypto) · Depends: C-1
- **Milestone 1 status (2026-12-22):** built, not accepted by hand. The text below about the skeleton is superseded by the build. Real mRemoteNG export not tested.
- **Milestone 1 (owner decision 2026-12-22), original scope:** only the crate skeleton was in place: `crates/ferrolink-import` with the C11 API, and `mremoteng::plan(path, password)` returns "not available yet" until this task is built. The import security rule (no `legacy_security`, no certificate pin, no password unless `save_passwords`) is in the API module comment. No dependency on T-033 or the spikes for this milestone; the reverse-engineering note above still applies to the implementation.
- Owns: `crates/ferrolink-import/src/mremoteng.rs`, `crates/ferrolink-import/tests/fixtures/mremoteng/**`, `crates/ferrolink-import/tests/mremoteng.rs`
- Reads: mRemoteNG source on GitHub: the XML deserializer for confCons (schema 2.6+) and the AEAD cryptography provider (AES-GCM, PBKDF2 key derivation, default password "mR3m"). Verify every detail against the source; do not guess.
- Steps:
  1. Parse with `quick-xml`. Root attributes give the encryption engine, block cipher mode, KDF iterations, whether the full file is encrypted, and the `Protected` check value.
  2. Decrypt the `Protected` value with the user's password or the default; if it fails, return `ImportError::WrongPassword`. Support full-file encryption.
  3. Map `Node Type="Container"` → `Folder`, `Type="Connection"` with `Protocol="RDP"` → `Connection`: Name, Hostname, Port, Username, Domain, Password (decrypted, into `credentials`), UseConsoleSession → admin_session, Resolution (FitToWindow/Fullscreen/WxH/SmartSize), Colors (16/24/32 bits), RedirectClipBoard, RDGatewayUsageMethod/Hostname → Gateway, Favorite. `Inherit*="true"` attributes → leave that field `None` (inherit) instead of copying the value. Non-RDP protocols → warning "skipped N SSH/VNC/… connections".
  4. Build fixtures by encrypting known values with the same algorithm (write a small fixture generator test helper, `#[ignore]`d) and keep 3 fixture files: default password, custom password, full-file encrypted.
- Tests: `imports_tree_and_inheritance`, `decrypts_default_password`, `decrypts_custom_password`, `wrong_password_errors`, `full_file_encryption`, `skips_non_rdp_with_warning`, `maps_resolution_and_colors`.
- Done when: tests pass. Manual: a real export with 500+ entries (provided by the user, not committed) imports in under 2 s with folders and inheritance intact.

## V-014 Import RDCMan .rdg and .rdp batches

- Wave V1 · Model: implementer · Depends: C-1
- **Milestone 1 status (2026-12-22):** built, not accepted by hand. The text below about the skeleton is superseded. A real `.rdg` file is not tested.
- **Milestone 1 (owner decision 2026-12-22), original scope:** the skeleton was in place: `rdcman::plan`, `rdpbatch::plan` and `apply::apply` return "not available yet" until this task is built. `Store::import_batch` (one atomic write) is available for `apply`. No dependency on T-033 or the spikes for this milestone.
- Owns: `crates/ferrolink-import/src/rdcman.rs`, `crates/ferrolink-import/src/rdpbatch.rs`, `crates/ferrolink-import/src/lib.rs`, `crates/ferrolink-import/src/api.rs` (bodies), `crates/ferrolink-import/tests/rdcman.rs`, fixtures under `tests/fixtures/rdcman/**`
- Steps: `.rdg` (schema 3): `group` → Folder, `server/properties/name` → host, `displayName` → name, `logonCredentials` username/domain (passwords are DPAPI-protected: read on Windows for the account that saved the file, since 2026-12-23; used credential profiles become credentials), `remoteDesktop` size and full-screen, `connectionSettings/port`; `inherit="FromParent"` → `None`. `rdpbatch`: each file through `rdpfile::to_connection`, name collisions get " (2)". `plan_import` dispatches by source; `apply_import` creates folders first (re-mapping ids), then connections, then credentials into the secret store; returns counts.
- Tests: `rdg_groups_become_folders`, `rdg_inherit_from_parent_is_none`, `rdg_password_warning`, `rdp_batch_name_collisions`, `apply_import_under_folder`.
- Done when: tests pass.

## V-015 .rdp: gateway keys and export

- Wave V1 · Model: implementer · Depends: C-1
- Owns: `crates/ferrolink-core/src/rdpfile.rs`
- Steps: remove the MVP gateway warning; map `gatewayhostname` with port (`host:port`), `gatewayusagemethod` (0 = do not use, 1 = always use, 2 = use if direct fails → treat as always, 3 = use default settings → do not use, 4 = do not use, bypass for local addresses → do not use); `promptcredentialonce:i:1` → `use_target_credentials`; `gatewaycredentialssource` (0 ask/NTLM, 1 smart card, 4 select later) is kept in `extra_rdp`, never interpreted as "same credentials". Verify these values against the Microsoft RDP file settings documentation before coding; `drivestoredirect:s:` → first local path → `redirect_folder`; `audiomode:i:0` → audio true, `2` → false; export writes them back.
- Tests: `gateway_roundtrip`, `gateway_port_parsed`, `drive_redirect_first_path`, `audio_mode_mapping`, plus all MVP rdpfile tests still pass.
- Done when: tests pass.

## V-016 Transport: SOCKS5 and HTTP CONNECT

- Wave V1 · Model: implementer · Depends: C-1
- Owns: `crates/ferrolink-transport/src/proxy.rs`
- Steps: `pub async fn connect_via(gateway: &Gateway, creds: Option<&Credentials>, target_host, target_port, timeout) -> Result<TcpStream, TransportError>` for `Socks5` (RFC 1928 + username/password RFC 1929, domain-name address type so DNS happens at the proxy) and `HttpConnect` (`CONNECT host:port HTTP/1.1`, `Proxy-Authorization: Basic` when credentials given; accept any 2xx). Hand-written, no proxy crate. Errors use `TransportError::Proxy(msg)`.
- Tests: `socks5_no_auth` and `socks5_user_pass` against a minimal in-test SOCKS5 server, `http_connect_ok`, `http_connect_407_error`, `proxy_timeout`.
- Done when: tests pass.

## V-017 Transport: SSH jump host

- Wave V1 · Model: implementer · Depends: C-1
- Owns: `crates/ferrolink-transport/src/ssh_jump.rs`, `crates/ferrolink-transport/src/known_hosts.rs`
- Steps: with `russh`: connect to the jump host, authenticate (password from credentials, or ssh-agent, or key file), open a `direct-tcpip` channel to target:port, and return it as a type implementing `AsyncRead + AsyncWrite + Unpin + Send` (`channel.into_stream()`). Host keys: own `known_hosts` file in the config dir (OpenSSH format, hashed hosts not required); unknown key → `HostKeyCallback` (C-1) returns accept/reject and accepted keys are appended; changed key → `TransportError::HostKeyChanged`.
- Tests: `known_hosts_add_and_match`, `known_hosts_changed_detected`; `jump_roundtrip` against an `openssh-server` container `#[ignore = "needs docker"]`.
- Done when: tests pass. Manual: an RDP session through the jump host works in the lab (after V-018).

## V-018 Session: RD Gateway and proxy wiring

- Wave V1 · Model: ferrolink-spike (Sonnet: MS-TSGU integration) · Depends: C-1, S6, V-016, V-017
- Owns: body of `gateway::open_path` and the rest of `crates/ferrolink-session/src/gateway.rs` (C-1 already wired the call in `connect.rs`)
- Reads: `docs/notes/S6.md`
- Steps: in `gateway::open_path`, choose the network path from `settings.gateway`: Direct → `connect_tcp`; Socks5/HttpConnect → `connect_via`; SshJump → `ssh_jump` stream; RdGateway → `gateway.rs` using IronRDP's MS-TSGU transport per S6 notes, with `gateway_credentials` (or target credentials when `use_target_credentials`). Emit `Stage("gateway")`. Gateway auth failure → `Disconnected(AuthFailed("gateway: …"))`.
- Tests: `path_selection_by_gateway_kind` (pure function), `gateway_auth_failure_maps_reason` (fake), lab test `rd_gateway_connect` `#[ignore]`.
- Done when: tests pass. Manual: connect through RD Gateway on Server 2022 and 2025, SOCKS5 and SSH jump in the lab.

## V-019 Session: Kerberos and KDC proxy

- Wave V1 · Model: ferrolink-spike (Sonnet: CredSSP/Kerberos) · Depends: C-1, S6, V-018
- Owns: body of `auth::select_mechanism` and the rest of `crates/ferrolink-session/src/auth.rs`
- Steps: per S6 notes, prefer Kerberos when the username is a UPN or `DOMAIN\user` and a KDC is reachable (DNS SRV `_kerberos._tcp.<realm>`) or `kdc_proxy_url` is set; fall back to NTLM unless `settings.require_kerberos` is true (C-1). `SecurityInfo.auth` reports the mechanism.
- Tests: `mechanism_selection` (pure), lab tests `#[ignore]`.
- Done when: tests pass. Manual: Kerberos works from a non-domain Mac via KDC proxy in the lab.

## V-020 Session: clipboard files

- Wave V1 · Model: ferrolink-spike (Sonnet: CLIPRDR file streams) · Depends: C-1, S2
- Owns: bodies in `crates/ferrolink-session/src/clipboard_files.rs` (hooks wired by C-1)
- Steps: per S2 notes: local copy of files (UI sends `PasteFiles(paths)` when the user pastes or drags files into the window) → announce FileGroupDescriptorW, serve file-contents requests in 64 KiB chunks, emit `FileTransfer` progress; remote copy → download into a temp dir, then put the file list on the local clipboard (arboard supports file lists only on some OSes; where not, emit `SessionEvent::RemoteFilesReady(paths)` and the UI offers "Save to…").
- Tests: `file_descriptor_encoding`, `chunked_contents_response`, `progress_events_monotonic`.
- Done when: tests pass. Manual: copying a 1 GB file both ways works in the lab.

## V-021 Session: drive redirection (one folder)

- Wave V1 · Model: implementer (or ferrolink-spike if S2 says IronRDP lacks it) · Depends: C-1, S2
- Owns: bodies in `crates/ferrolink-session/src/drive/**` (hooks wired by C-1)
- Steps: per S2 recommendation. Share name = folder's file name (sanitized, ≤ 7 chars uppercase is NOT required by Windows; keep ≤ 32). Read-write. Path traversal: every server path is resolved under the shared root after normalizing `..` and rejecting absolute paths and symlinks leaving the root.
- Tests: `path_traversal_rejected`, `symlink_escape_rejected`, `directory_listing_encoding`, plus S2's IRP tests.
- Done when: tests pass. Manual: Explorer on the server can browse, copy in and copy out of `\\tsclient\<name>`.

## V-022 Session: audio output

- Wave V1 · Model: implementer · Depends: C-1
- Owns: bodies in `crates/ferrolink-session/src/audio.rs` (channel line wired by C-1)
- Steps: when `audio` is true, accept PCM 44.1/48 kHz 16-bit stereo formats only (advertise those); play through `cpal` with a 100 ms jitter buffer; drop audio when the buffer exceeds 500 ms. Volume follows the server's volume PDU.
- Tests: `format_negotiation_prefers_48k`, `jitter_buffer_drops_when_over_500ms`.
- Done when: tests pass. Manual: audio plays in the lab on all three OSes without audible gaps on LAN.

## V-023 PQ policy enforcement and reporting

- Wave V1 · Model: implementer · Depends: C-1, S3
- Owns: `crates/ferrolink-transport/src/tls.rs`
- Steps: per S3 notes, set group order per policy (Prefer: hybrids first, then classic; Require: hybrids only; Off: classic only), including the NIST hybrids Windows uses. `tls_info` reports `pq_hybrid` correctly for each.
- Tests: `group_order_per_policy`, `pq_flag_from_group_name`, local rustls server tests: `prefer_negotiates_hybrid_with_hybrid_server`, `require_fails_against_classic_server`.
- Done when: tests pass; lab results match S3's table.

## V-024 Terminal engine (SSH)

- Wave V1 · Model: implementer · Depends: C-1, V-017
- Owns: `crates/ferrolink-term/**`
- Steps: implement C10: `russh` client session, PTY request (`xterm-256color`, cols/rows), shell channel; output bytes fed into `alacritty_terminal` (`Term` + its `vte` parser) to maintain the grid; `Resize` sends window-change; host key check uses `ferrolink_transport::known_hosts` (V-017).
- Tests: `grid_updates_from_bytes` (feed ANSI sequences, check cells), `resize_changes_grid`, `host_key_unknown_event`, `ssh_roundtrip` `#[ignore = "needs docker"]`.
- Done when: tests pass; `echo hello` round-trip works against Windows OpenSSH in the lab.

## V-025 Keyboard grab per OS

- Wave V1 · Model: ferrolink-spike (contains `unsafe`) · Depends: C-1, S7
- Owns: `crates/ferrolink-ui/src/session/grab/**` (the only place in ferrolink-ui allowed to use `unsafe`, with `#![allow(unsafe_code)]` on that module and a `// SAFETY:` comment per block)
- Steps: per S7 notes: `pub trait KeyboardGrab { fn start(&mut self, window: &winit::window::Window) -> Result<(), GrabError>; fn stop(&mut self); }` with Windows (low-level hook forwarding Win, Alt+Tab, Alt+Esc, Ctrl+Esc to the session when the window is focused and grab is on), macOS (event tap if accessibility permission granted, otherwise a one-time explanation), Linux X11/Wayland per notes. Always-local escape: Ctrl+Alt+Home releases the grab.
- Tests: `escape_combo_detected`, platform tests `#[ignore]` with manual steps in hand-off.
- Done when: Win key and Alt+Tab go to the remote session on Windows when grabbed; escape combo always works.

---

## V-030 Manager mode

- Wave V2 · Model: implementer · Depends: V-010, V-011, T-024, T-025
- Owns: `crates/ferrolink-ui/src/manager/**`, and in `crates/ferrolink-ui/src/launcher/**` the "Manage…" toggle and the connect call (`workspace::deliver_or_spawn` when `open_sessions_in == Tab`, else the MVP spawn)
- Steps: split view: left a tree (folders and connections, icons, expand state in `AppSettings.tree_expanded`), search box filtering the tree (`find` + tags `tag:web`), drag and drop to move (calls `move_connection`), multi-select with Shift/Ctrl → "Bulk edit" (form with tri-state fields → `bulk_update`). Right: property form (reuse `ConnectionForm`) showing inherited values with their source ("from folder Datacenter", "from profile Admins"). Folder form: name, profile, settings overrides. Context menus: New connection here, New folder, Rename (F2), Delete (folder: ask MoveChildren vs DeleteChildren), Connect, Connect as admin, Open SSH terminal (calls `crate::terminal::open`, filled by V-033).
- Tests: `tree_build_from_store` (pure), `search_filters_with_tags`, `inherited_source_labels`, `bulk_edit_patch_from_tristate`.
- Done when: 2,000 sample connections in 50 folders stay smooth (60 fps scroll) and all actions work.

## V-031 Tabbed workspace process

- Wave V2 · Model: implementer · Depends: S7, V-025, T-029
- Owns: `crates/ferrolink-ui/src/workspace/**`
- Steps: per S7 architecture: one winit window, a tab strip (session name, status dot, close), N `Controller`s from T-029 (reuse, do not copy), only the active tab uploads textures; inactive tabs keep their session alive. Implement `workspace::deliver_or_spawn` (C-1): if no workspace process is listening, spawn `ferrolink --workspace <args>`; otherwise deliver the args through a local socket in the config dir (`workspace.sock` / named pipe on Windows) — this is the one place where an existing process is reused, and only when the user chose tabs. Ctrl+Tab / Ctrl+Shift+Tab switch tabs (kept local even under keyboard grab), Ctrl+W closes.
- Tests: `tab_switch_only_active_uploads`, `socket_message_roundtrip`, `closing_last_tab_exits`.
- Done when: 8 sessions in tabs run concurrently in the lab; switching is instant.

## V-032 Connection form: 1.0 fields

- Wave V2 · Model: implementer · Depends: V-010, V-016, V-017, V-018
- Owns: `crates/ferrolink-ui/src/dialogs/connection_form.rs`, `crates/ferrolink-ui/src/dialogs/defaults_page.rs`
- Steps: enable Gateway (None / RD Gateway / SOCKS5 / HTTP proxy / SSH jump, with their fields and a "Credentials: same as target / separate" choice), PQ policy (Off / Prefer / Require with an explanation line), redirected folder (folder picker via `rfd`), audio, SSH port/user, profile picker, tags.
- Tests: `gateway_fields_per_kind`, `separate_gateway_credentials_key`, `pq_require_warning_shown`.
- Done when: all fields round-trip through the store and .rdp export.

## V-033 Terminal UI

- Wave V2 · Model: implementer · Depends: V-024, V-030
- Owns: `crates/ferrolink-ui/src/terminal/**` (entry points `ToolbarAction::OpenTerminal` and the manager context menu already call `terminal::open`)
- Steps: egui terminal widget drawing the `TermGrid` with a monospace font, 256 colours + truecolor, cursor, selection with mouse, copy (Ctrl+Shift+C) / paste (Ctrl+Shift+V), scrollback 10,000 lines; opens as its own window (or tab when workspace mode). Entry points: session toolbar "Terminal", launcher/manager context menu "Open SSH terminal". Credentials: `SecretKey::Ssh(id)`, else reuse the RDP credentials, else prompt; same save-bar flow.
- Tests: `color_mapping_256`, `selection_to_text`, `paste_bracketed`.
- Done when: `vim` and `powershell` render correctly over SSH to Windows.

## V-034 Import wizard UI

- Wave V2 · Model: implementer · Depends: V-013, V-014
- **Milestone 1 status (2026-12-22):** built, not accepted by hand. The wizard and the **Import…** button are in `ferrolink-ui`.
- **Milestone 1 (owner decision 2026-12-22), original scope:** the dependencies `ferrolink-import` and `rfd` are added to `ferrolink-ui` so the wizard can use them; no UI code was planned for milestone 1. Depends on V-013 and V-014 as before, not on T-033 or the spikes.
- Owns: `crates/ferrolink-ui/src/dialogs/import_wizard.rs`
- Steps: three steps: choose source (mRemoteNG, RDCMan, .rdp files) and file(s) → password prompt if needed → preview tree with counts and warnings, target folder, "Import credentials into keychain" checkbox → apply and show the summary.
- Tests: `wizard_step_transitions`, `summary_text`.
- Done when: importing the user's real mRemoteNG file works end to end.

## V-036 Command line 1.0

- Wave V2 · Model: implementer · Depends: C-1, V-018
- Owns: `crates/ferrolink-cli/src/**`, `apps/ferrolink/src/**`
- Steps: `/g:<gateway>` now maps to `Gateway::RdGateway{host, port 443 or given, use_target_credentials: true}`; `--open "Folder/Name"` uses `find_by_path`; `--workspace`; update help text and exit-code docs; tests updated (`gateway_exits_5` becomes `gateway_maps_to_rd_gateway`).
- Tests: `gateway_maps_to_rd_gateway`, `open_by_folder_path`, `workspace_flag`.
- Done when: tests pass.

---

## V-040 Signed installers and auto-update

- Wave V3 · Model: implementer · Depends: T-032
- Owns: `.github/workflows/release.yml`, `packaging/**`
- Steps: Windows: sign the MSI and exe (Azure Trusted Signing or a code-signing certificate from repository secrets); macOS: Developer ID signing, hardened runtime, notarization with `notarytool`, stapling, DMG; Linux: .deb, .rpm, AppImage, Flatpak manifest (Flathub later). Auto-update: `axoupdater` (cargo-dist) checking GitHub releases at most once a day, user-confirmed install, setting to turn it off. Secrets only via repository secrets; document required secrets in `packaging/README.md`.
- Done when: a release tag yields signed, notarized artifacts; an older install updates to the newer one.

## V-041 Scale and performance tests

- Wave V3 · Model: implementer · Depends: V-010, V-030
- Owns: `crates/ferrolink-core/benches/**`, `crates/ferrolink-ui/benches/**`, `docs/testing/performance.md`
- Steps: `criterion` benches: store open with 2,000 connections (< 50 ms), `find` over 2,000 (< 1 ms), `resolve` for all (< 5 ms), tree build (< 10 ms). Startup: measure launcher cold start to first frame (< 500 ms target) with a timing log line. Document results per OS.
- Done when: all targets met or follow-up tasks proposed.

## V-035 German localization and accessibility

- Wave V3 (runs alone: touches all UI files) · Model: implementer (mechanical edits; Sonnet review) · Depends: all V2 tasks
- Owns: `crates/ferrolink-ui/src/**` (string extraction only), `crates/ferrolink-ui/locales/**`
- Steps: `fluent-bundle` with `en` and `de` bundles; replace every user-visible string with a lookup; language follows the OS (`sys-locale`) with an override in settings. Accessibility: egui's AccessKit integration on; every icon-only button has a label; focus order checked in the launcher and dialogs.
- Tests: `all_keys_present_in_de` (every key in en exists in de), `no_hardcoded_strings` (a test that greps `ui.label("` / `ui.button("` literals outside tests and fails if any remain).
- Done when: the UI is fully German with `LANG=de_DE`; a screen reader announces launcher controls.

## V-042 1.0 acceptance run

- Wave V3 (last) · Model: ferrolink-spike (Sonnet) · Depends: all 1.0 tasks
- Owns: `docs/reviews/V-042.md`
- Steps: execute every "Done when" item of the 1.0 tasks (C-1, S2–S7, V-010 to V-041) and the full lab matrix; record evidence; propose follow-up tasks for failures.
- Done when: every item passes or has a deferral agreed with the user.
