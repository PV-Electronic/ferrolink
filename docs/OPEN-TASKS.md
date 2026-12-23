# Open findings and task list: getting FerroLink working end to end

Purpose: one list that the coordinator and the agents can work from. Status of each task is in `docs/plan/STATUS.md`. Each item says what is needed, who can do it, and whether it needs your decision. Last updated 2026-12-16 at main `963961b`. Everything is pushed to GitHub.

Legend: **[code]** an agent can do it · **[lab]** needs a real server or machine · **[you]** needs your decision or action.

## A. Blockers for a releasable MVP

Progress: A1 to A9 are done. A1/A2 merged in `a1f4047`; A3 to A6 in `218f2c3`; A7 and A8 in `9e46dca`; A9 (push) done on 2026-12-16.

| # | Item | Type | Source |
|---|---|---|---|
| A1 | DONE: T-032 release builds: review and merge. Cargo sections are on `task/T-032-t-032-run` (`20518b6`). Review still to run. | [code] | T-032 hand-off |
| A2 | DONE: Full third-party licence texts in every release archive. THIRD-PARTY-NOTICES.md only has a table. Needs a generator and an include-list change. Legal requirement. | [code] | T-032 hand-off |
| A3 | DONE: Wire `/edit` to `run_edit_dialog` and `/l` to `monitors::list` in `apps/ferrolink/src/main.rs`. | [code] | T-028 review |
| A4 | DONE: Parse-error branch in `main.rs` calls `logging::logs_dirs(None, false)`, which ignores `--config`. | [code] | T-031 review, T-026 |
| A5 | DONE: `WindowControl::set_title` in `session/window.rs`; `LivePorts::window` ignores `WindowOp::Title`. Window title must show "Disconnected — name". | [code] | T-029 review |
| A6 | DONE: Duplicate `connect_xrdp` in `crates/ferrolink-session/tests/connect.rs` panics without the lab variables. | [code] | T-030 review |
| A7 | DONE: Contract C8 wording: `spawn_session` runs on its own thread and ignores `rt`; stage events differ (`tcp` with `dns`, `licensing` instead of `nla`, no `capabilities`); `legacy_security` overrides `require_nla`. Update the contract. | [code] contract change | T-020 review |
| A8 | DONE: Contract C8b: `ClipboardState::set_enabled` returns `Option<ClipboardMessage>`, and the engine announces local text when redirection is turned back on. | [code] contract change | T-021 review |
| A9 | DONE: Push local work to GitHub so the Linux and Windows CI runs. Currently only the single public commit is on origin. | [you] approval | — |

## B. Manual checks that need a real machine (cannot be done by an agent)

| # | Check | Task | Needs |
|---|---|---|---|
| B1 | Launcher checklist steps 1–19 | T-024 | your Mac, `docs/handoff/T-024.md` |
| B2 | Connection form checklist steps 1–11 | T-025 | your Mac, `docs/handoff/T-025.md` |
| B3 | Keychain round trip: `cargo test -p ferrolink-secrets -- --ignored keyring_roundtrip` | T-015 | your Mac |
| B4 | CI on Linux and Windows for the merged state | T-011, T-030 | DONE for `daca1ab`: CI passed on all three systems (after the Windows test fix) |
| B5 | Windows lab server with NLA: first connect prompts, save works, second connect is instant, certificate-change warning | T-020, T-029 | lab Windows server |
| B6 | Legacy Standard RDP Security path against a real server (xrdp with `security_layer=rdp`, or a Windows server that allows only it) | T-020, T-035 | lab |
| B7 | Reactivation after resize; typing in US and DE layouts; mouse; wheel; Ctrl+Alt+Del; copy and paste both ways; live resize at 100% and 150% | T-021 | lab |
| B8 | Overlay visual check on macOS, Windows and Linux (`overlay_demo`); default button and Escape; full-screen auto-hide; screen reader names | T-023 | three OSes |
| B9 | Session window: 60 fps moving square on three OSes; resize; full screen; HiDPI mouse mapping | T-022 | three OSes |
| B10 | Double-click a `.rdp` on macOS, Linux and Windows opens a session window; check the UTI resolves to `com.microsoft.rdp` | T-027 | three OSes |
| B11 | `ferrolink /edit x.rdp` saves a file that mstsc still opens | T-028 | Windows with mstsc |
| B12 | GitHub Actions run of `integration.yml` and the Windows server matrix | T-030 | PARTLY: default tests pass on three OSes (the Linux-only failure of `a_server_gets_only_one_session_process` is fixed). The xrdp lab job gets no first frame on the GitHub runner (the session connects, no frame in 60 s) but passes against the same container on a Mac, amd64 and arm64, so it now runs by hand only (workflow_dispatch) |
| B13 | Checklist ready: `docs/testing/release-check.md`. Install each release artifact and launch it | T-032 | push a test tag on a fork |
| B14 | Verify the objc2 calls in the macOS open-file handler against current docs | T-027 | Mac, Context7 access |
| B15 | Acceptance run of the whole MVP | T-033 | all of the above |

## C. Findings to fix (no blocker, but should be done)

| # | Item | Source |
|---|---|---|
| C1 | Stuck keys: release events are dropped while egui wants input. Controller follow-up says handled; verify on the lab. | T-022 review, T-029 |
| C2 | Toolbar must request a repaint at its hide time on an idle pointer. Controller follow-up says handled; verify. | T-023 review, T-029 |
| C3 | Dialogs opened from controller state, not from the Enter key. Verify on the lab. | T-023 review, T-029 |
| C4 | DONE (2026-12-21): controller tests `trust_and_remember_replaces_the_pin_of_a_saved_connection`, `connect_once_keeps_the_saved_pin`, `profile_credentials_are_used_when_the_connection_has_none`, `connection_credentials_win_over_the_profile`. Pinned-certificate decision on a saved connection has no test (replace on "Trust and remember", keep on "Connect once"); profile-key fallback untested. | T-029 review |
| C5 | DONE (2026-12-21): the test now asserts scale and keyboard layout. `stored_creds_used_without_prompt` does not assert scale or keyboard layout. | T-029 review |
| C6 | Cursor reapply after hovering the toolbar; initial size uses the monitor, not the work area. | T-022 review |
| C7 | Trackpad scroll speed in the session window. | T-022 review |
| C8 | Asymmetric clipboard cap (UTF-8 before CRLF expansion, UTF-16 incoming); incoming exact-cap boundary untested. | T-021 review |
| C9 | `wheel_skips_zero_axes` only checks the event count. | T-021 review |
| C10 | DONE (2026-12-21): `effective_check` is covered by unit tests in `connect.rs` (no pin, matching pin with colons and case, differing pin even when the system trusts the certificate), and the session tests cover match, mismatch and reject. Pin of an untrusted-but-unpinned certificate is compared by fingerprint only; add a session-level test where possible. | T-020 review |
| C11 | DONE (2026-12-21): `legacy_security_switch_connects_to_a_standard_security_only_server` (fake server, three connections, MCS frame arrives, no refusal). Legacy path has an integration test for refusal only; add a test for `legacy_security: true` with a fake server. | T-020 review |
| C12 | `spawn_session` in `edit_rdp.rs` duplicates `launcher::spawn::spawn_process`; share it (`pub(crate)`). | T-028 review |
| C13 | Or-insert in `edit_rdp.rs` means a key can never be deleted by saving. Fine until an extra-key editor exists. | T-028 review |
| C14 | Lossy cast `scale_factor() as f32`. | T-028 review |
| C15 | Secret store: test that a TOML file is written after Save. | T-031 review |
| C16 | Real logging setup and panic hook are private to the binary; the secret-leak test uses its own. Expose or cover them. | T-031 review |
| C17 | DONE (2026-12-21): a poisoned lock is recovered with `into_inner`. A poisoned `FILES` mutex in the macOS handler drops files; recover with `into_inner`. | T-027 review |
| C18 | T-035 review follow-ups: failure race in `stream.rs` (partly fixed in T-020); forged StandardOnly by a network attacker (never remember a host; confirm on every connect, done); `libfuzzer-sys` not in the workspace; test-only code in the library (partly gated); cert sizing; incomplete key zeroing; unverified salted MAC on Windows. | T-035 review |
| C19 | Nightly fuzz job from the T-035 note is not added (needs `libfuzzer-sys`: owner decision). | T-030 hand-off |
| C20 | `run-tests.sh` for the xrdp lab is not run in CI. | T-030 review |
| C21 | DONE (2026-12-21): section 7 retitled "Manual check against a Windows host". `docs/testing/lab.md` section 7 title does not match its content. | T-030 review |
| C22 | DONE: `docs/ONBOARDING.md` already links `docs/testing/lab.md`. `docs/ONBOARDING.md` should link to `docs/testing/lab.md`. | T-030 review |
| C24 | DONE (2026-12-21): 12 unused dependencies removed (`321635e`); clippy has no manifest warnings. Unused-dependency manifest warnings (`ferrolink-session`: cpal, ironrdp-rdpdr, ironrdp-rdpsnd, tempfile; `ferrolink-ui`: fluent-bundle, gethostname, rfd; others). Remove or justify. | clippy output |
| C25 | T-011 review: temp file not removed when write or sync fails; sync failure leaves memory stale; untested reload failure and future-schema refusal; contract comment says "mtime or size", code uses length and SHA-256. | T-011 review |
| C26 | T-013/T-014/T-024/T-025 minor review items: toast on repeated reload failure; more shortcut tests; `--` guard for file args; footer hints; drop-down labels (V-035). | T-024, T-025 reviews |
| C27 | T-015: `default_store` probe not zeroized; serde_json buffers; `from_input("CORP\\")` returns an empty username. | T-015 review |
| C28 | T-027/T-032: footer attribution. Some commits say Haiku, the project rule is Opus 5.5 (`CLAUDE.md` memory). Decide whether to amend the unpushed commits. | your decision |
| C29 | Commit `89f8663` was made from the uncommitted working tree; its message is a summary written from the diff. Re-read the CLI and cargo-file hunks and correct the message if needed. | self-check |
| C30 | Session action panel has 8 commands in one row (Ctrl+Alt+Del, Clipboard, Smart sizing, Full screen, Zoom out, Zoom in, Disconnect, Security details). The standard allows 3 to 5 commands in at most 3 groups. Owner decides which ones move to a menu or a group. See `docs/UI-STANDARD.md` section 2. | UI standard review |
| C31 | Bar texts over 11 characters: "Ctrl+Alt+Del", "Clipboard: off", "Smart sizing: off", "Exit full screen", "Security details", "Hide action panel", "+ New connection". Shorten or accept as a documented exception. | UI standard review |
| C32 | The Recent row menu and tooltip say "Remove from recent" (sentence case). The menu test does not cover that menu. Decide the case and add the entry to the test. | UI standard review |
| C33 | Same command, different text: "New Connection" (macOS File menu), "+ New connection" (launcher bar), "New connection" (manual); "Settings…" (macOS) and "Settings" (bar, no "…" although a page opens). One text per command. | UI standard review |
| C34 | Launcher messages: short notes and errors are toasts, not the status bar and the info bar of the owner's rule (`docs/design/status-bar.md`, "Not done yet"). Session errors are a bar at the bottom. Decide where each kind goes. | UI standard review |
| C35 | "Edit…", "New" and "Settings" do nothing and say nothing while another dialog is open. The rule says a command that cannot run says why. Also: greyed launcher menu entries do not exist. | UI standard review |
| C36 | "Forget Saved Password" removes a password at once, with no question and no Undo. It also reports "Saved password removed" when there was none. Decide whether it needs a question. | UI standard review, `docs/design/ui-guidelines.md` |
| C37 | The defaults page closes without asking when it has unsaved changes. The connection form asks "Discard your changes?". Add the question to the defaults page, or document why not. | Brief for the change, UI standard |
| C38 | Full screen shortcut on macOS: `docs/design/ui-guidelines.md` says ⇧⌘F; the code and the manual use Cmd+Ctrl+F (`session/window.rs`). Align the design table with the code, or change the code. | UI standard review |
| C39 | The star button tooltip says "Add to favorites" / "Remove from favorites", not on or off. The owner's rule asks for the state in the tooltip of a switch. | UI standard review |
| C40 | The discard question is an inline bar inside the form. `docs/design/ui-guidelines.md` says questions use `egui::Modal`. Decide which one applies. | UI standard review |
| C41 | Keyboard layout for Swiss English: the code maps every Swiss locale that is not French or Italian to Swiss German, so an English-speaking Swiss user gets the German Swiss layout. The layout list has no English Swiss layout. Decide the mapping. | `session/keymap.rs`, `klid_for_locale` |
| C42 | "This server is already open" brings the window to the front on macOS only. On Windows and Linux it only shows the message. Decide whether the other systems need it. | `launcher/actions.rs`, `platform/mod.rs` |
| C43 | Undo list keeps at most 10 deleted connections (`UNDO_LIMIT`). An 11th delete ends the Undo of the oldest one early, and its passwords are removed then. The manual says about 6 seconds or when FerroLink closes. Document this or change the limit. | `launcher/actions.rs` |
| C44 | Screenshots and manual checks for the new screens are missing: the **All connections** list, the **Keyboard layout** row, the session panel with grey buttons, the discard question. The manual has no screenshots yet. Run the checks in `docs/testing/release-check.md`, section 5. | `docs/testing/release-check.md` |

## D. Housekeeping

| # | Item | Needs |
|---|---|---|
| D1 | DONE: all merged worktrees and branches removed (including `wt-S8` and `wt-public`); only `main` remains. Commits are reachable through main. | — |
| D2 | Disk space: worktrees are gone; about 37 GiB free after the cleanup. | — |
| D3 | `docs/plan/STATUS.md`: branch names for T-030 to T-032 are `task/T-03x-t-03x-run`; the workflow pattern is `task/<ID>-<slug>`. Cosmetic. | — |

## E. Order of work

Done: steps 1 to 4 of the earlier plan (code fixes A1 to A8, licence texts, push A9, first GitHub run).

1. Read the xrdp lab job of the run for `963961b` (B12). Fix it, or record it as a lab-setup issue.
2. B-items on your machines and the lab (B1 to B3, B5 to B11, B13, B14). Use `docs/testing/macos-windows-test-set.md` and record the results there.
3. B15 acceptance run (T-033), once the results are recorded.
4. C-items as time allows; C28 needs your decision.
5. After T-033: spikes S2, S3, S4, S6, S7, then contract task C-1 and the V1 tasks (`docs/plan/20-v1-tasks.md`).

## F. 1.0 milestone 1: folders, tags and import

Status: built, not accepted by hand (see `docs/plan/STATUS.md`). The checks are in `docs/testing/release-check.md`, section 6.

| # | Item | Type | Source |
|---|---|---|---|
| F1 | Real mRemoteNG export is not tested. Only files made in our own tests are read. Test with a real export (example data only). | [you] | release-check I1 to I3 |
| F2 | A real Remote Desktop Connection Manager `.rdg` file is not tested. | [you] | release-check I4 |
| F3 | mRemoteNG files from versions 2.7 to 2.9 are tested only with files we made ourselves. | [you] | `crates/ferrolink-import/tests/mremoteng.rs` |
| F4 | Bulk edit of connections is not in this milestone. | [code] later | `docs/plan/20-v1-tasks.md`, V-010 and V-030 |
| F5 | Drag and drop in the connection tree is not in this milestone. Use **Move to Folder…**. | [code] later | `docs/plan/20-v1-tasks.md`, V-030 |
| F6 | RD Gateway: the value is imported and kept, but the session does not use it, and the form shows **Gateway** greyed out with **Not available yet**. The warnings say **RD Gateway settings are kept, but FerroLink does not use them yet.** (or the counted form for mRemoteNG and RDCMan). Remove that wording when V-015 is built. | [you] decision | `crates/ferrolink-core/src/rdpfile.rs`, `crates/ferrolink-import/src/rdcman.rs`, `connection_form.rs` `later_row` |
| F7 | Done: credentials window, folder default credential and the Sign-in choice (`docs/design/credentials.md`). Not accepted by hand. | done | release-check C1 to C8 |
| F8 | Done: after a refused shared credential the sign-in window offers to update it. Not accepted by hand. | done | release-check G5 |
| F16 | **Save & Connect** with a new own password starts the session while the password is still being written. Check that the session reads the new one. | [you] check | release-check C8 |
| F9 | Keyboard access to the folder menu is not checked. Right-click is the only verified way. | [code] check | release-check F4 |
| F10 | Done: the launcher button is **New Folder…**, the same text as the menu entry. | done | `docs/UI-STANDARD.md` |
| F11 | The Undo list keeps the last 10 deletions. An older delete loses its Undo, and its passwords are removed then. The manual says this. | [you] decision | C43 |
| F12 | Where mRemoteNG and Remote Desktop Connection Manager keep their files is not in the manual. The official mRemoteNG documentation page could not be read to confirm the mRemoteNG location, so the manual leaves it out. Add it when it is confirmed. | [code] doc | `manual/shared/import.md` |
| F13 | Passwords for a `.rdp` batch are never imported; the file's stored passwords are Windows-only. Decide whether a note in the wizard is enough. | [you] check | `crates/ferrolink-import/src/rdpbatch.rs` |
| F14 | Licences: `packaging/licenses/THIRD-PARTY-LICENSES.txt` was out of date at release 0.5.172 (it was last built on 2026-12-17, and `Cargo.lock` changed on 2026-12-21). It is regenerated in this milestone. `THIRD-PARTY-NOTICES.md` still listed 45 crates that are no longer in the lock file. Both are fixed in this milestone. | done | `scripts/gen-third-party-licenses.py --check` |
| F15 | `CDLA-Permissive-2.0` (`webpki-root-certs`) is not in `deny.toml` or the generator's `ALLOWED` list. No change needed: the crate is in `Cargo.lock` only and is not part of any Windows, macOS or Linux build (`cargo tree --target`). Ask the owner before a target that uses it is added. | done | `deny.toml` |
