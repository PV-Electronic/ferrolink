# Open findings and task list: getting FerroLink working end to end

Purpose: one list that the coordinator and the agents can work from. Status of each task is in `docs/plan/STATUS.md`. Each item says what is needed, who can do it, and whether it needs your decision. Nothing here is pushed to GitHub.

Legend: **[code]** an agent can do it · **[lab]** needs a real server or machine · **[you]** needs your decision or action.

## A. Blockers for a releasable MVP

Progress: A1 (T-032 release builds) merged in `a1f4047`. A2 (licence texts) done in the same merge. A3, A4, A5, A6 merged in `218f2c3`. A7 and A8 are in contract task C-2 (`task/C-2-contract-clipboard-wording`), being implemented now. A9 waits for your approval.

| # | Item | Type | Source |
|---|---|---|---|
| A1 | T-032 release builds: review and merge. Cargo sections are on `task/T-032-t-032-run` (`20518b6`). Review still to run. | [code] | T-032 hand-off |
| A2 | Full third-party licence texts in every release archive. THIRD-PARTY-NOTICES.md only has a table. Needs a generator and an include-list change. Legal requirement. | [code] | T-032 hand-off |
| A3 | Wire `/edit` to `run_edit_dialog` and `/l` to `monitors::list` in `apps/ferrolink/src/main.rs`. | [code] | T-028 review |
| A4 | Parse-error branch in `main.rs` calls `logging::logs_dirs(None, false)`, which ignores `--config`. | [code] | T-031 review, T-026 |
| A5 | `WindowControl::set_title` in `session/window.rs`; `LivePorts::window` ignores `WindowOp::Title`. Window title must show "Disconnected — name". | [code] | T-029 review |
| A6 | Duplicate `connect_xrdp` in `crates/ferrolink-session/tests/connect.rs` panics without the lab variables. | [code] | T-030 review |
| A7 | Contract C8 wording: `spawn_session` runs on its own thread and ignores `rt`; stage events differ (`tcp` with `dns`, `licensing` instead of `nla`, no `capabilities`); `legacy_security` overrides `require_nla`. Update the contract. | [code] contract change | T-020 review |
| A8 | Contract C8b: `ClipboardState::set_enabled` returns `Option<ClipboardMessage>`, and the engine announces local text when redirection is turned back on. | [code] contract change | T-021 review |
| A9 | Push local work to GitHub so the Linux and Windows CI runs. Currently only the single public commit is on origin. | [you] approval | — |

## B. Manual checks that need a real machine (cannot be done by an agent)

| # | Check | Task | Needs |
|---|---|---|---|
| B1 | Launcher checklist steps 1–19 | T-024 | your Mac, `docs/handoff/T-024.md` |
| B2 | Connection form checklist steps 1–11 | T-025 | your Mac, `docs/handoff/T-025.md` |
| B3 | Keychain round trip: `cargo test -p ferrolink-secrets -- --ignored keyring_roundtrip` | T-015 | your Mac |
| B4 | CI on Linux and Windows for the merged state | T-011, T-030 | push (A9) |
| B5 | Windows lab server with NLA: first connect prompts, save works, second connect is instant, certificate-change warning | T-020, T-029 | lab Windows server |
| B6 | Legacy Standard RDP Security path against a real server (xrdp with `security_layer=rdp`, or a Windows server that allows only it) | T-020, T-035 | lab |
| B7 | Reactivation after resize; typing in US and DE layouts; mouse; wheel; Ctrl+Alt+Del; copy and paste both ways; live resize at 100% and 150% | T-021 | lab |
| B8 | Overlay visual check on macOS, Windows and Linux (`overlay_demo`); default button and Escape; full-screen auto-hide; screen reader names | T-023 | three OSes |
| B9 | Session window: 60 fps moving square on three OSes; resize; full screen; HiDPI mouse mapping | T-022 | three OSes |
| B10 | Double-click a `.rdp` on macOS, Linux and Windows opens a session window; check the UTI resolves to `com.microsoft.rdp` | T-027 | three OSes |
| B11 | `ferrolink /edit x.rdp` saves a file that mstsc still opens | T-028 | Windows with mstsc |
| B12 | GitHub Actions run of `integration.yml` and the Windows server matrix | T-030 | push (A9) |
| B13 | Install each release artifact and launch it | T-032 | push a test tag on a fork |
| B14 | Verify the objc2 calls in the macOS open-file handler against current docs | T-027 | Mac, Context7 access |
| B15 | Acceptance run of the whole MVP | T-033 | all of the above |

## C. Findings to fix (no blocker, but should be done)

| # | Item | Source |
|---|---|---|
| C1 | Stuck keys: release events are dropped while egui wants input. Controller follow-up says handled; verify on the lab. | T-022 review, T-029 |
| C2 | Toolbar must request a repaint at its hide time on an idle pointer. Controller follow-up says handled; verify. | T-023 review, T-029 |
| C3 | Dialogs opened from controller state, not from the Enter key. Verify on the lab. | T-023 review, T-029 |
| C4 | Pinned-certificate decision on a saved connection has no test (replace on "Trust and remember", keep on "Connect once"); profile-key fallback untested. | T-029 review |
| C5 | `stored_creds_used_without_prompt` does not assert scale or keyboard layout. | T-029 review |
| C6 | Cursor reapply after hovering the toolbar; initial size uses the monitor, not the work area. | T-022 review |
| C7 | Trackpad scroll speed in the session window. | T-022 review |
| C8 | Asymmetric clipboard cap (UTF-8 before CRLF expansion, UTF-16 incoming); incoming exact-cap boundary untested. | T-021 review |
| C9 | `wheel_skips_zero_axes` only checks the event count. | T-021 review |
| C10 | Pin of an untrusted-but-unpinned certificate is compared by fingerprint only; add a session-level test where possible. | T-020 review |
| C11 | Legacy path has an integration test for refusal only; add a test for `legacy_security: true` with a fake server. | T-020 review |
| C12 | `spawn_session` in `edit_rdp.rs` duplicates `launcher::spawn::spawn_process`; share it (`pub(crate)`). | T-028 review |
| C13 | Or-insert in `edit_rdp.rs` means a key can never be deleted by saving. Fine until an extra-key editor exists. | T-028 review |
| C14 | Lossy cast `scale_factor() as f32`. | T-028 review |
| C15 | Secret store: test that a TOML file is written after Save. | T-031 review |
| C16 | Real logging setup and panic hook are private to the binary; the secret-leak test uses its own. Expose or cover them. | T-031 review |
| C17 | A poisoned `FILES` mutex in the macOS handler drops files; recover with `into_inner`. | T-027 review |
| C18 | T-035 review follow-ups: failure race in `stream.rs` (partly fixed in T-020); forged StandardOnly by a network attacker (never remember a host; confirm on every connect, done); `libfuzzer-sys` not in the workspace; test-only code in the library (partly gated); cert sizing; incomplete key zeroing; unverified salted MAC on Windows. | T-035 review |
| C19 | Nightly fuzz job from the T-035 note is not added (needs `libfuzzer-sys`: owner decision). | T-030 hand-off |
| C20 | `run-tests.sh` for the xrdp lab is not run in CI. | T-030 review |
| C21 | `docs/testing/lab.md` section 7 title does not match its content. | T-030 review |
| C22 | `docs/ONBOARDING.md` should link to `docs/testing/lab.md`. | T-030 review |
| C23 | `docs/help/server-without-tls.md` still says the client cannot connect to such a server. Update it. | T-020 review |
| C24 | Unused-dependency manifest warnings (`ferrolink-session`: cpal, ironrdp-rdpdr, ironrdp-rdpsnd, tempfile; `ferrolink-ui`: fluent-bundle, gethostname, rfd; others). Remove or justify. | clippy output |
| C25 | T-011 review: temp file not removed when write or sync fails; sync failure leaves memory stale; untested reload failure and future-schema refusal; contract comment says "mtime or size", code uses length and SHA-256. | T-011 review |
| C26 | T-013/T-014/T-024/T-025 minor review items: toast on repeated reload failure; more shortcut tests; `--` guard for file args; footer hints; drop-down labels (V-035). | T-024, T-025 reviews |
| C27 | T-015: `default_store` probe not zeroized; serde_json buffers; `from_input("CORP\\")` returns an empty username. | T-015 review |
| C28 | T-027/T-032: footer attribution. Some commits say Haiku, the project rule is Opus 5.5 (`CLAUDE.md` memory). Decide whether to amend the unpushed commits. | your decision |
| C29 | Commit `89f8663` was made from the uncommitted working tree; its message is a summary written from the diff. Re-read the CLI and cargo-file hunks and correct the message if needed. | self-check |

## D. Housekeeping

| # | Item | Needs |
|---|---|---|
| D1 | Remove merged worktrees and branches after the reviews are complete. Keep `wt-S8` (blocked), `wt-public` and anything unmerged. | your OK |
| D2 | Rebuild space: `cargo clean` ran in the 16 merged worktrees on your approval; check disk again before large builds. | — |
| D3 | `docs/plan/STATUS.md`: branch names for T-030 to T-032 are `task/T-03x-t-03x-run`; the workflow pattern is `task/<ID>-<slug>`. Cosmetic. | — |

## E. Order of work

1. A3, A4, A5, A6 (small code fixes, one agent each, disjoint files) → Sonnet review → merge.
2. A7, A8 (contract changes via a `C-n` spike task) → review → merge, then C1 and the clipboard re-announce.
3. A2 (licence texts) then A1 (review and merge T-032).
4. A9 push, when you approve it. Then B4 and B12 run on GitHub.
5. B-items on your machines and the lab (B1–B3, B5–B11, B13–B14).
6. B15 acceptance run (T-033), once all of the above is recorded.
7. C-items as time allows; D items at the end.
