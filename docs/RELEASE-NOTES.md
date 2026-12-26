# FerroLink release notes

## 0.9.180 — 2026-12-26

**Backup**
- **Backup…** in the top bar saves connections, credentials or both to one file, and restores them. Credentials are encrypted with a password you choose.

**Credentials**
- **Move Logins Here…** in the Credentials window turns the logins saved on single connections and folders into shared credentials, after a preview.
- The Credentials window shows **Used by** for the selected credential.

**SSH**
- Each connection row has a **screen** icon (remote desktop) and a **console** icon (SSH).
- **Open SSH Terminal** in a connection's menu runs the system's `ssh` in Windows Terminal, macOS Terminal or your Linux terminal. **SSH user** and **SSH port** are under Advanced.
- **Help…** shows a script that sets up OpenSSH Server on Windows Server 2012 to 2025, with **Copy Script**. It is also in a connection's **More** menu.

**Older servers**
- New switch **Allow older TLS encryption** (connection form; off by default) for servers that only offer CBC encryption, such as Windows Server 2012 R2. It uses the operating system's TLS 1.2.

**Windows**
- No console window opens behind the app when it is started from Explorer or a shortcut (Windows 11 24H2 and later).
- `ferrolink.exe` has the FerroLink icon.

**Look**
- Larger text and controls.
- Import from Remote Desktop Connection Manager: credential profiles become credentials; on Windows the passwords are taken over too.
- A bar at the top holds **New Connection…**, **Credentials…** and **Settings…**; the field below is labelled **Quick connect:**.
- **All connections** is drawn as a tree with arrows, icons and guide lines. Each folder line has a **+** button (**Add New Connection**).
- **Favorites** is shown only when a connection is a favorite.
- The version is now 0.9.<build>.

**Sign-in**
- After a shared credential was refused, FerroLink offers to update it when you sign in with the same user.

**Credentials**
- New **Credentials…** window (top bar; macOS also in the FerroLink menu): add, edit, delete, notes, new password.
- A folder can have a **Default credential**. Connections inherit it.
- A connection has **Sign-in**: **Inherit**, a credential, or **Own login** with its own password.

**Launcher**
- **All connections** is a tree of folders. Click a folder, or press **Enter** or **Space**, to open it. **Tab** moves between the rows.
- New buttons on the **All connections** line: **New Folder…** and **Import…**.
- Folder menu: **Add New Connection…**, **New Folder…**, **Edit Folder…**, **Delete Folder** (empty folder) or **Delete Folder…** (folder with contents).
- Deleting a folder with contents asks first: **Keep contents** moves the contents one level up, **Delete everything** removes them. **Undo** brings the folder back.
- **Move to Folder…** in the **More** menu of a connection.
- Search by tag in quick connect: `tag:web`.
- The empty list says **Add or import a connection to see it here.**

**Connection and folder forms**
- Tags: enter them in **Tags**, separated by commas. Existing tags are offered under the field.
- Folder: choose the folder of a connection. **No folder** is the top level.
- Settings for everything in a folder. A connection uses its own value first, then its folder, then the defaults. **reset** removes an own value.
- A folder never holds a password and never turns on old, insecure RDP security.

**Import**
- Import from mRemoteNG (`confCons.xml`), Remote Desktop Connection Manager (`.rdg`) and `.rdp` files.
- Preview before the import. Passwords are imported only when you tick the box, and are stored in the password store.
- Skips connections that already exist, so a second import of the same file adds nothing.
- RD Gateway settings are kept, but FerroLink does not use them yet.

**Sign-in dialog**
- A typed password is removed from the undo history of the password field.

## 0.5.172 (2026-12-22)

**Launcher**
- New list **All connections**: every saved connection, favorites included, sorted by name.
- The right-click menu of a connection now has **Connect**, **Connect as Admin**, **Edit…**, **More** (**Duplicate**, **Copy Hostname**, **Forget Saved Password**) and **Delete**.
- **Forget Saved Password** removes the saved password of one connection. The connection stays, and the next connect asks for the password again.
- Deleting a connection also removes its saved passwords, once **Undo** is no longer offered. **Undo** keeps the password.
- The **Allow old, insecure RDP security** tick in quick connect clears after each connect and when the field is emptied.
- On a Mac, the key labelled delete removes the selected connection.

**Connection form**
- New row **Keyboard layout** under **Advanced**. **Follow system** uses your computer's language and region. Many more languages and regions now map to the right layout, for example Switzerland, Austria, Belgium, the Nordic countries, Poland, Czechia, Hungary, Turkey, Portugal and Brazil.
- Esc or a click outside a changed form asks **Discard your changes?**. An unchanged form closes at once, and **Cancel** always closes at once.

**Session window**
- A message says when the password could not be saved, or when the choice **Never for this host** could not be stored.
- The action panel remembers whether it is hidden and where it is. A session started with `/public` remembers nothing.
- **Smart sizing** and the zoom buttons are grey when they cannot work. The hover text says why.
- While connecting, the window shows the step (for example **Looking up the server**) and a **Cancel** button. Esc cancels too. Once connected, Esc goes to the remote computer.

**macOS**
- Files opened from Finder are no longer lost after an internal error.

## 0.5.169 (2026-12-21)

- **Repository moved** to `github.com/PV-Electronic/ferrolink`. The update check and all links in the app and manual use the new address; the old address redirects.
- Fixes the CI formatting check that failed on the 0.5.168 tag. No change to the program otherwise.

## 0.5.168 (2026-12-18)

- **Version scheme:** the version is now `0.5.<build>`; the build number goes up by 1 on every commit (`BUILD`, `scripts/bump-build.py`, `.githooks/pre-commit`).
- **macOS:** one universal build for Apple silicon and Intel, as a disk image (`.dmg`) and as a zipped app.
- **Windows x64:** a setup (installer) in its own zip, next to the standalone exe zip. The exe carries its C runtime, so no Visual C++ redistributable is needed.
- Linux and Windows ARM64 archives are unchanged. Release files are built by GitHub and are not notarised; the macOS app is signed ad hoc there, so saved passwords prompt again after each update.

## 0.1.1 (2026-12-17)

First published release. Early software: the end-to-end checks on real Windows servers and by hand on Windows and Linux are still open (see `docs/OPEN-TASKS.md`).

### New since the 0.1.0 MVP build (which was never published)

- About page with **Check for updates**, and a user manual in `manual/`.
- Quick connect to old servers, passwords asked once per program run, one window per server with a state dot, centred dialogs, movable action panel, new icons.
- A TLS handshake the server ends is explained as such.
- An installed macOS app keeps its settings in `~/Library/Application Support/FerroLink`.
- Fixes: "capabilities exchange" error on some servers; window titles and connection details.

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
- **Not verified on Windows or Linux by hand.** Only macOS has been run locally; CI builds and tests all three.
- **Clipboard:** text that exists while redirection is off is not announced when it is turned back on. An engine and contract change is needed (C8b).
- **`/edit` and `/l` are not dispatched** in `main.rs`, so the commands do nothing yet.
- **Parse-error logs** go beside the program instead of under `--config`.
- **Window title** does not change to "Disconnected"; the bar under the image shows it instead (`WindowControl::set_title` missing).
- **Signing and installers:** this release has archives only (no disk image, setup program, .deb or MSI) and no notarisation. A macOS build made on a Mac with a Developer ID certificate is signed with it, so "Always Allow" on saved passwords survives updates; other builds (including the CI release build) are ad-hoc signed and macOS asks again after each update.
- **Multi-monitor listing** works only once per process (winit allows one event loop per process).
- **Trackpad scroll** in the session window is slow (pixel deltas are passed through unscaled).
- Not implemented (1.0 scope): gateways, proxies, Kerberos, encrypted vault, import tools, tabs, manager mode, SSH jump host, audio, drive redirection.

### Upgrade and install notes

Download the archive for your system from the Releases page, or build from source with `cargo run -p ferrolink`. See `manual/`.
