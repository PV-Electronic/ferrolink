# FerroLink release notes

## 0.1.0 (MVP build, not yet released)

Status: the MVP is built and merged on the local `main` branch. It is not pushed, not tagged, and not signed. The end-to-end checks on a real server are still open (see `docs/OPEN-TASKS.md`).

FerroLink is a cross-platform RDP client and connection manager in Rust, built on IronRDP. Product: FerroLink by PV-Electronic. Licence: MIT.

### What is in this build

**Launcher and connections**
- Launcher window with quick connect, favourites, recent connections and keyboard shortcuts (Cmd/Ctrl+K, N, E, D, `,`). Delete has undo.
- Connection form and defaults page.
- Connection store with file locking and atomic writes. Secrets go to the OS keychain (memory store for tests).

**About, updates, manual**
- About page (team, author, contact, manual, version and build) with **Check for updates**, which runs only when pressed and reads `version.json` of the latest GitHub release.
- User manual in `manual/`, by operating system.

**Command line**
- mstsc-style options (`/v:`, `/w:`, `/h:`, `/f`, `/admin`, and others) and GNU-style options.
- `ferrolink /edit <file.rdp>` opens the edit dialog for an `.rdp` file (code merged; dispatch still open, see below).
- `ferrolink /l` lists monitors (code merged; dispatch still open).
- `/public` mode: no config or log files are written.
- Logs go to a per-process file, pruned after 7 days. Development builds keep logs beside the program.

**`.rdp` files**
- Parse, write and map `.rdp` files. Unknown keys are kept and written back.
- Keys that could change security are never acted on from a file.
- macOS, Linux and Windows file association are prepared (packaging files and the Windows registry notes). Not yet verified by double-click on each OS.

**Connecting**
- TCP, TLS, certificate pinning. A pin always decides; a pin change always asks, even when the system trusts the certificate.
- Legacy servers that only support Standard RDP Security: opt-in per connection; a connection with the switch on connects without a warning, otherwise each attempt is confirmed; never a silent downgrade. Verified against xrdp only; Windows is untested.
- Servers that only offer CBC cipher suites over TLS 1.2 (typically old Windows Server versions) cannot be connected yet; the error says so. See `docs/notes/old-tls-servers.md`.
- Session engine: connect and active stage, including reactivation and resize handling.
- Input (scancode table, Ctrl+Alt+Del), clipboard (text, 4 MiB cap, redirection can be turned off), and display resize with debounce.
- Session window with fit-window, smart sizing and full screen (Ctrl+Alt+Enter; Cmd+Ctrl+F on macOS).
- Overlay: toolbar with auto-hide, certificate dialog (first trust and changed pin), credential prompt (password zeroized after use), save-credentials bar.
- Controller wires window, session, store and secrets together, with exit codes 0, 3, 4 and 6.

**Quality and release**
- Tests: 356 across the workspace, all passing on the clean `main` checkout (format, clippy with warnings as errors, tests).
- Secret-leak test: a synthetic canary password must not appear in logs, stderr, panic text or config files.
- Integration tests: the xrdp test is ignored by default and runs only with lab variables. A CI workflow runs the default tests on Linux, Windows and macOS without secrets.
- Lab guide: `docs/testing/lab.md`.
- Release packaging config (cargo-dist, macOS app-bundle script, Windows registration script). Unsigned.

### Known limitations in this build

- **Not verified on a real Windows server.** Only xrdp was tested. NLA, the legacy path and reactivation are open lab checks.
- **Not verified on Windows or Linux by hand.** Only macOS has been run locally. CI on Windows and Linux has not run yet (not pushed).
- **Clipboard:** text that exists while redirection is off is not announced when it is turned back on. An engine and contract change is needed (C8b).
- **`/edit` and `/l` are not dispatched** in `main.rs`, so the commands do nothing yet.
- **Parse-error logs** go beside the program instead of under `--config`.
- **Window title** does not change to "Disconnected"; the bar under the image shows it instead (`WindowControl::set_title` missing).
- **Release archives** do not yet include the full text of every third-party licence. This is a legal requirement that is not met yet, so the release must not be published until it is.
- **Signing and installers:** no installers (.deb, MSI) and no notarisation. A macOS build made on a Mac with a Developer ID certificate is signed with it, so "Always Allow" on saved passwords survives updates; other builds (including the CI release build) are ad-hoc signed and macOS asks again after each update.
- **Multi-monitor listing** works only once per process (winit allows one event loop per process).
- **Trackpad scroll** in the session window is slow (pixel deltas are passed through unscaled).
- Not implemented (1.0 scope): gateways, proxies, Kerberos, encrypted vault, import tools, tabs, manager mode, SSH jump host, audio, drive redirection.

### Upgrade and install notes

Not applicable yet: there is no published build. Build from source with `cargo run -p ferrolink`.
