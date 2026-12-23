# FerroLink test set: macOS and Windows

Purpose: a manual test set for a tester with a macOS machine and a Windows machine. It covers what automated tests cannot: windows, keyboard, file association, dialogs, and a real RDP connection.

Status of the code: all MVP tasks are merged on `main` (see `docs/plan/STATUS.md`). Automated checks pass on a clean checkout. Use this document to record results; do not commit credentials or real host addresses.

## 0. Before you start

### Tester data (not committed)

Write these down on paper or in a password manager. Never put them in a file in the repository.

- **Lab Windows server:** host name or IP, a test user name and password (a test account only, not a real one), and the domain if any.
- **Second server (optional):** a host that only allows the old "Standard RDP Security" mode, for the legacy test (section 8).

### Build on each machine

Install Rust 1.95 or newer (`rustup`), and the platform tools listed in `docs/ONBOARDING.md`.

macOS:
```bash
cd FerroLink
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

Windows (PowerShell):
```powershell
cd FerroLink
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

Expected: all three commands exit 0. Record the totals.

### Use a test config folder

Every manual test below uses a throwaway config folder, so your real connection list is not touched:

macOS:
```bash
cargo run -p ferrolink -- --config /tmp/ferrolink-test
```

Windows:
```powershell
cargo run -p ferrolink -- --config $env:TEMP\ferrolink-test
```

### Results column

Each test has a result column. Use: **P** pass, **F** fail (write what you saw), **S** skipped (write why), **N/A** not applicable on this platform.

---

## 1. Automated checks (both platforms)

| ID | Test | Expected | Result |
|---|---|---|---|
| A-1 | Run the three build commands in section 0 | exit 0 on both | |
| A-2 | `cargo test -p ferrolink-secrets -- --ignored keyring_roundtrip` | passes; uses the real OS keychain (macOS Keychain, Windows Credential Manager) | |
| A-3 | `cargo run -p ferrolink -- --version` | prints "ferrolink 0.1.0" and exits 0 | |
| A-4 | `cargo run -p ferrolink -- /?` | prints help and exits 0 | |
| A-5 | `cargo run -p ferrolink -- /bad-option` | prints an error and "Run 'ferrolink /?' for help.", exits 2 | |

---

## 2. Launcher window (T-024)

Start with an empty test config folder: `cargo run -p ferrolink -- --config <test folder>`.

| ID | Steps | Expected | Result |
|---|---|---|---|
| L-1 | Start the launcher | window "FerroLink" opens; the **Quick connect:** field has focus; the list says "No recent connections" | |
| L-2 | Type a host name in the quick connect field | a row "Connect to <text>" appears | |
| L-3 | Press Enter in the quick connect field | a session process starts (a session window may show an error because no server is reachable; the launcher stays open) | |
| L-4 | Press Cmd/Ctrl+N | New connection form opens | |
| L-5 | Press Cmd/Ctrl+, | Defaults page opens | |
| L-6 | Close the form with Cancel (or Escape) | form closes; nothing is saved | |
| L-7 | Create a connection (name, host) and save it | it appears in the saved list | |
| L-8 | Select it and press D | it shows as a favourite (star); it moves to Favorites | |
| L-9 | Select it and press E | edit form opens with the saved values | |
| L-10 | Right-click (or the context menu) and choose "Duplicate" | a copy appears | |
| L-11 | Select a connection and press Delete | it disappears; an Undo option is offered | |
| L-12 | Choose Undo | the connection comes back | |
| L-13 | Quit and start the launcher again with the same config folder | the saved, favourite and recent entries are still there | |
| L-14 | Dark and light theme (system setting) | text is readable in both; no clipped labels | |
| L-15 | Narrow the window to its minimum width | nothing is cut off; buttons stay reachable | |

## 3. Connection form and defaults (T-025)

| ID | Steps | Expected | Result |
|---|---|---|---|
| F-1 | Open New connection; leave Host empty; press Enter | form stays open; no crash | |
| F-2 | Type host "10.0.0.5:3390" (any test value) | host becomes the address and port 3390 | |
| F-3 | Type an IPv6 address in brackets, for example "[::1]:3389" | parsed as address with port 3389 | |
| F-4 | Leave Name empty and type a host | Name follows the host until you edit Name | |
| F-5 | Set a Domain and a User, save | the saved connection shows them | |
| F-6 | Change a value that equals the default, save | it is stored as "inherit" (no override) | |
| F-7 | Defaults page: change the default port, save | new connections use it | |
| F-8 | Connection form: switch "Old Windows server (Standard RDP Security)" on, save, reopen | switch is still on | |
| F-9 | Defaults page: no legacy switch is shown | (the defaults never store legacy security) | |

## 4. Command line and `.rdp` files (T-013, T-014)

| ID | Steps | Expected | Result |
|---|---|---|---|
| C-1 | `ferrolink /v:<host> /w:1280 /h:720` (test value) | session process starts with those settings; the window shows a connection attempt | |
| C-2 | `ferrolink /v:<host>:3390` | port 3390 is used | |
| C-3 | `ferrolink /f /v:<host>` | session starts in full screen | |
| C-4 | `ferrolink /admin /v:<host>` | session title shows "(admin)" | |
| C-5 | `ferrolink /gateway:<host>` | prints that gateways are not supported in this version; exits with code 5 | |
| C-6 | `ferrolink /h` (no value) | prints help (the same as `/?`) | |
| C-7 | `ferrolink /l` | lists monitors with id, size and scale; exits 0 (on a machine with no display, it may skip with a message) | |

## 5. Editing a `.rdp` file (T-028)

Create a small test file `test.rdp` with `full address:s:<host>` and an extra unknown line such as `custom test key:s:keep-me`.

| ID | Steps | Expected | Result |
|---|---|---|---|
| E-1 | `ferrolink /edit test.rdp` | edit dialog opens with the host filled in | |
| E-2 | Change the port, click Save | the file's `full address` now includes the port | |
| E-3 | Open the saved file in a text editor | `custom test key:s:keep-me` is still there, unchanged | |
| E-4 | Open the file with Microsoft Remote Desktop (Windows: mstsc) | it opens and shows the new host | |
| E-5 | Choose "Save and connect" | the file is saved and a session starts | |

## 6. `.rdp` file association (T-027)

| ID | Steps | Expected | Result |
|---|---|---|---|
| R-1 (macOS) | Build the app bundle (`packaging/macos/build-app.sh`, see T-032 hand-off), then double-click a `.rdp` file | FerroLink opens a session attempt for that file | |
| R-2 (macOS) | Check the UTI with Finder "Get Info" on a `.rdp` file | type is "Remote Desktop Connection" (`com.microsoft.rdp`) | |
| R-3 (Windows) | Run `packaging\windows\register-rdp.ps1` (see `register-rdp.md`), then double-click a `.rdp` file | FerroLink opens a session attempt | |
| R-4 (Windows) | Run `register-rdp.ps1 -Unregister` | the association is removed; other `.rdp` settings (for example OpenWithProgids) are untouched | |

## 7. Session window and session overlay (T-022, T-023)

These run without a server.

| ID | Steps | Expected | Result |
|---|---|---|---|
| S-1 | `cargo run -p ferrolink-ui --example session_shell` | a window opens with a yellow square moving smoothly over a gradient | |
| S-2 | Resize the window | the image stays centred and keeps its aspect ratio | |
| S-3 | Press Ctrl+Alt+Enter (Cmd+Ctrl+F on macOS) | full screen on; again to turn it off | |
| S-4 | Move the mouse over the image, then over the letterbox bars | input events are counted only over the image | |
| S-5 | HiDPI screen (macOS retina) | scale 2 is printed | |
| O-1 | `cargo run -p ferrolink-ui --example overlay_demo` | toolbar, certificate dialog, credential prompt and save bar are shown with sample data | |
| O-2 | In the toolbar sample, use each button | each button reacts (text or state changes) | |
| O-3 | Certificate dialog (first trust): Enter | "Connect once" runs (primary button) | |
| O-4 | Certificate dialog (changed pin): Enter | "Cancel" runs (primary button; a changed certificate is not trusted by default) | |
| O-5 | Legacy warning: Escape | cancels; "Connect anyway" is red and not the default | |
| O-6 | Credential prompt: type a password and press Enter | password is masked (dots); submit works | |
| O-7 | Full screen, toolbar: move the pointer to the top edge | toolbar appears; leave it, it hides after about 1.5 s | |
| O-8 | Turn on a screen reader (VoiceOver on macOS, Narrator on Windows) and tab through the dialogs | every field and button is announced with a name | |

## 8. Real session on a Windows server (lab, T-020, T-021, T-029)

Requires the lab Windows server (see `docs/testing/lab.md`). Use the test account from section 0.

| ID | Steps | Expected | Result |
|---|---|---|---|
| W-1 | Connect to the lab server with the test account (first time) | certificate dialog (first trust) appears; "Trust and remember" then the desktop appears | |
| W-2 | Check the certificate fingerprint in the dialog against the server (lab notes) | fingerprints match | |
| W-3 | Save credentials in the save bar | save bar appears after a successful connect | |
| W-4 | Close the session and connect again | connects without a password prompt; no certificate prompt | |
| W-5 | Connect with a wrong password (test account only) | "Saved credentials were rejected" or a password error; no crash | |
| W-6 | Type in the session: letters, umlauts (DE layout), Shift, Ctrl+C in a Notepad window | characters appear correctly; Ctrl+C works | |
| W-7 | Mouse: move, click, drag, wheel (vertical) | the pointer follows; clicks and scrolling work | |
| W-8 | Toolbar: Ctrl+Alt+Del | the Windows security screen opens | |
| W-9 | Copy text in the remote session, paste it locally, and the other way | text arrives on both sides | |
| W-10 | Turn clipboard redirection off in the toolbar, copy remotely | local clipboard does not change | |
| W-11 | Resize the local window | the remote desktop resizes after a short delay | |
| W-12 | Change the server certificate (lab) and connect | a changed-certificate warning appears; default is Cancel | |
| W-13 | Close the window | session ends; the process exits with code 0 | |

## 9. Legacy server (Standard RDP Security, optional, T-035)

Only on a server that allows Standard RDP Security only.

| ID | Steps | Expected | Result |
|---|---|---|---|
| G-1 | Connect without the "Allow old, insecure RDP security" switch on | the warning "Connect to <host> without TLS?" appears (Cancel is the default); Cancel closes the window | |
| G-2 | Choose "Connect anyway" in that warning | the session starts for this attempt only; the saved connection is unchanged | |
| G-2b | In the launcher, type the host and tick "Old server (Standard RDP Security)" under the field, then press Enter | the host is saved as a connection with the old-server switch on and connects without a warning | |
| L-16 | Look at the bottom bar | slim bar: "N connections · M favorites" on the left (hidden when the window is narrow), "About" on the right (Windows and Linux). At the top: New Connection…, Credentials…, Settings… with shortcut hints | |
| G-3 | Disconnect and connect again (switch off) | the warning appears again (the choice is not remembered) | |
| G-4 | Tick "Allow old, insecure RDP security" in the connection, save and connect | connects without a warning; the title says Standard RDP security | |

## 10. Keychain and secret safety (T-015, T-031)

| ID | Steps | Expected | Result |
|---|---|---|---|
| K-1 | Save credentials (W-3), then look in the OS keychain (macOS Keychain Access, Windows Credential Manager) | an entry for "dev.ferrolink" exists | |
| K-2 | Look in the test config folder after a session | no password text in any file under it | |
| K-3 | Look in the log folder (see section 11) after a session | no password text in any log | |
| K-4 | Remove the keychain entry, then connect | password prompt appears again | |

## 11. Logs and public mode (T-026)

| ID | Steps | Expected | Result |
|---|---|---|---|
| P-1 | Run with `--debug` | log file is created in the logs folder beside the program | |
| P-2 | Run with `/public` | no config or log files are created | |
| P-3 | Log folder (release builds): macOS `~/Library/Logs/FerroLink`, Windows `%ProgramData%\FerroLink\logs` | log files are named `ferrolink-<date>-<pid>.log` and are older than 7 days pruned at start | |

## 12. Release package (T-032)

| ID | Steps | Expected | Result |
|---|---|---|---|
| D-1 | Unzip the release archive for your OS | `LICENSE`, `THIRD-PARTY-NOTICES.md` and `THIRD-PARTY-LICENSES.txt` are present | |
| D-2 | Start the program from the archive | starts; no install needed | |
| D-3 | Windows: the zip contains `register-rdp.ps1` | script runs and registers `.rdp` files for the current user | |

---

## 13. Sign-off

| Platform | Tester | Date | Sections passed | Open issues (IDs) |
|---|---|---|---|---|
| macOS | | | | |
| Windows | | | | |

Open issues: write the test ID and the observed result, and the platform and OS version. Do not paste passwords, host addresses or key material into an issue.
