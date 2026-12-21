# Release check: install and try a published build

Purpose: the manual check of one published release (open tasks B13, B1 to B3 and the console-window question). Do it
on a Mac and on a Windows 11 PC with the files from the GitHub release page, not with a build from source.
The full feature test set is `docs/testing/macos-windows-test-set.md`; the launcher and form checklists are in
`docs/handoff/T-024.md` and `docs/handoff/T-025.md`.

Write results in a copy of this page, not in the repository. Never write passwords or real host names in it.
Use **P** pass, **F** fail (what you saw), **S** skipped (why).

Release under test: `v0.5.___`   Tester: ________   Date: ________

## 1. Download and verify (both systems)

| ID | Step | Expected | Result |
|---|---|---|---|
| R1 | Download the file for your system and its `.sha256` from the release page. | Files are listed on the page. | |
| R2 | Check the hash. macOS: `shasum -a 256 -c <file>.sha256`. Windows: `Get-FileHash <file>` and compare with the `.sha256` text. | Hash matches. | |

## 2. macOS universal (`FerroLink-<version>-macos-universal.dmg` or `.zip`)

| ID | Step | Expected | Result |
|---|---|---|---|
| M1 | Open the dmg and drag **FerroLink** to **Applications** (or unzip the zip and move the app). | The dmg window shows the app, the Applications link and the licence folder. | |
| M2 | First start: the GitHub build is signed ad hoc, so macOS may refuse. Use right-click, **Open**, **Open**. | The launcher opens after this one confirmation. | |
| M3 | In a terminal: `lipo -info /Applications/FerroLink.app/Contents/MacOS/ferrolink`. | `x86_64 arm64` (both). | |
| M4 | Menu **About**. | Developer team, author, contact, documentation link, version equals the release, build, language. | |
| M5 | **About**, **Check for updates** (once, by button only). | "Up to date" for the newest release; no request happens before the click. | |
| M6 | Quick connect to a lab host, sign in, tick **Remember** (keychain round trip, B3). Close, start again, connect again. | The second connect does not ask for the password. macOS may ask once for keychain access: allow it for this test. | |
| M7 | Launcher checklist `docs/handoff/T-024.md` steps 4 to 16. | As written there. | |
| M8 | Connection form checklist `docs/handoff/T-025.md`, manual verification steps. | As written there. | |
| M9 | Quit, delete the app, and check `~/Library/Application Support/FerroLink` holds only your test settings. | App gone; settings folder is yours to keep or delete. | |

## 3. Windows x64 (`FerroLink-<version>-windows-x64-setup.zip` and `ferrolink-x86_64-pc-windows-msvc.zip`)

| ID | Step | Expected | Result |
|---|---|---|---|
| W1 | Unzip the setup zip and run the setup. SmartScreen may warn (the file is not code-signed): **More info**, **Run anyway**. | The setup starts; licence page shows the MIT licence. | |
| W2 | Finish the setup, start FerroLink from the Start menu. | The launcher opens. **Does a black console window open behind it?** Write yes or no. | |
| W3 | **About**, version and **Check for updates**. | Same as M4 and M5. | |
| W4 | `ferrolink --version` and `ferrolink /?` in PowerShell. | Version and help text are printed in the terminal. | |
| W5 | Quick connect to a lab host (NLA). First connect asks for the password, **Remember** saves it, the second connect does not ask (B5). | As described. | |
| W6 | Launcher checklist steps from `docs/handoff/T-024.md` (Ctrl instead of Cmd). | As written there. | |
| W7 | Uninstall from **Settings, Apps**. | The program folder is removed; your config folder is not removed by the setup. | |
| W8 | Standalone exe: unzip `ferrolink-x86_64-pc-windows-msvc.zip` into a folder you can write to and start `ferrolink.exe`. | Starts without installing anything; `config` and `logs` appear beside it. | |

## 4. After the check

- Record every **F** as a line in `docs/OPEN-TASKS.md` (section C) with the release number.
- Answer W2 in the open-tasks list: if a console window shows, the console-window fix (a third `unsafe` module)
  is needed.
- Tell the coordinator which of B1, B2, B3 and B13 are done.
