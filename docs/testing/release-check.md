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

## 5. Checks for 0.5.172: launcher and session changes

Result: on 2026-12-22 the owner tried the macOS test build 0.5.171 (same code) and reported "everything fine". Results per
check were not recorded, and Windows is still open.

Purpose: manual checks of the changes in 0.5.172 (see `docs/RELEASE-NOTES.md`). Run them on a
Mac and on a Windows PC with a build of the new version. Use a lab host only, never a real server name in the results.
Open points that these checks cannot close are in `docs/OPEN-TASKS.md`, C44.

Keychain names: the passwords are stored under the service name `dev.ferrolink`. On a Mac, search for it in **Keychain
Access** (Passwords or login keychain). On Windows, look for entries with `ferrolink` in the name in **Credential Manager**
(Windows Credentials, Generic Credentials).

| ID | Step | Expected | Result |
|---|---|---|---|
| N1 | Start a session, hide the action panel and move it to another place. Close the session and FerroLink. Start FerroLink and open a session again. | The panel is still hidden, at the same place. A session started with `/public` does not change it. | |
| N2 | Connect to an address that does not answer. While it says **Connecting to**, press **Cancel**. Repeat and press **Esc** instead. | Both stop the connection and close the window. The step text is one of the plain steps, for example **Contacting the server**. | |
| N3 | Test A: connect to a server that cannot change its screen size. Hover over **Zoom in** and over **Smart sizing: on** or **Smart sizing: off**. Test B: connect to a server that can resize, with a fixed size set for the connection. Hover over **Smart sizing: on** or **Smart sizing: off**, then over **Zoom in**. | A: both buttons are grey. **Zoom in** says "Not available: this server cannot change the screen size"; **Smart sizing** says "Not available: this server cannot change the screen size, or the connection uses a fixed size". B: only **Smart sizing** is grey, with the same hover text as in A; **Zoom in** works. | |
| N4 | Save a connection with a password (tick **Save**, or choose **Save** in the question). Note its name. Delete it in the launcher. Wait about 10 seconds, then look for its password in Keychain Access (macOS) or Credential Manager (Windows). Compare the number of `dev.ferrolink` entries before and after. | The password entry is gone; the count is one lower. No other entry is removed. | |
| N5 | Delete a connection that has a saved password. Press **Undo** in the message within 6 seconds. Connect. | The connection is back. The connect does not ask for the password. | |
| N6 | On a connection with a saved password, right-click, **More**, **Forget Saved Password**. Connect. | The message **Saved password removed** appears. The connect asks for the password. The connection is still in the list. | |
| N7 | Edit a connection, open **Advanced**, set **Keyboard layout** to **German (Germany, Austria)**. Connect to a server with a text editor open. Type `ä ö ü ß`, then the dead keys `´` and `^` followed by `e` or `a`. Repeat with **Follow system** on a computer whose keyboard is different. | The characters on the server match the layout you chose. Dead keys make accented letters (if the server layout has them). With **Follow system** the layout follows your computer's language. | |
| N8 | On a Mac: select a connection and press the key labelled **delete**. Then click into the search or quick connect field, type text and press **delete** again. | The first press deletes the connection and shows **Undo**. The second press deletes only the text in the field. | |
| N9 | Open a saved connection, change its name, press **Esc**. Choose **Keep editing**. Press **Esc** again, then **Discard changes**. Open a connection, change nothing, press **Esc**. Open **Settings**, change a value, press **Esc**. | The question **Discard your changes?** appears. **Keep editing** keeps the form open; **Discard changes** closes it. The unchanged form closes at once. **Settings** closes without a question (known, see C37). | |
| N10 | In quick connect, type a new host, tick **Allow old, insecure RDP security**, press **Esc**. Tick it again, type a host name that FerroLink rejects, press Enter. | After Esc the tick is clear. With the rejected host name, a message says what is wrong and the tick stays on. | |
| N11 | Optional, if the password store can be made to refuse access (for example lock the keychain on a test account): connect with a typed password and choose **Save**. | A message in the session window says **Could not save the password. You will be asked again next time.** with **Close**. | |
| N12 | Open the **Recent** list, right-click an entry, choose **Remove from recent**. Use the trash icon on another entry. Check **All connections**. | Both entries leave **Recent**. The saved connections stay in **Favorites** (if starred) and in **All connections**. | |
| N13 | With no saved connection, look at **All connections**. Then add one. | The text **Add a connection to see it here.** is shown first; after the save, the connection is listed by name. | |
