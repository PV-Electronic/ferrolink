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

## 6. Checks for 1.0 milestone 1: folders, tags and import

Status: the code for folders, tags and import is built. None of it is accepted by hand yet. Run
these checks on a Mac and on a Windows PC with a build of this version. Use a test profile and example
data only: host names such as `server01.example.com`, never a real server name. Write results in a copy
of this page.

Not tested automatically, so these checks are the only proof:

- A real mRemoteNG export and a real Remote Desktop Connection Manager file. The automatic tests use
  files that we made ourselves. mRemoteNG files from versions 2.7 to 2.9 are tested only with those
  files.
- The look and the keyboard handling on Windows and macOS, and the file dialogs of both systems.
- Screen reader behaviour of the tree and the wizard.
- Very small windows, except the sizes that the automatic tests draw.
- The password store of each system (Keychain, Credential Manager). The automatic tests use an
  in-memory store.

### Folders, tags and the tree

| ID | Step | Expected | Result |
|---|---|---|---|
| F1 | With the mouse, click a folder name, then click it again. Point at the count at the right of the folder. | The folder opens and closes. The tooltip says **N connections** (or **1 connection**). | |
| F2 | With the keyboard only, press **Tab** from the first row until the focus passes the first screen of rows. Press **Enter** and **Space** on a folder row. | The focus is always visible. The list scrolls with the focus. Enter and Space open and close the folder. | |
| F3 | Choose **New Folder…** on the **All connections** line. Enter the name `Customers`, choose **Save**. Right-click `Customers`, choose **New Folder…**, enter `Web`, **Save**. Enter `a/b` as a name. | `Customers` is at the top level, `Web` inside it. For `a/b` the message **the folder name must not contain '/'** appears and the form stays open. | |
| F4 | Right-click a folder, choose **Add New Connection…**. Also press the **+** button on the folder line. | The form opens with the folder already chosen in **Folder**. | |
| F5 | Right-click a connection, **More**, **Move to Folder…**. Choose `Customers/Web`, choose **Move**. Repeat with **Cancel**. | The connection moves and the folder opens to show it. **Cancel** changes nothing. The dialog text reads **Choose the folder of “name”.** | |
| F6 | Right-click an empty folder, choose **Delete Folder**. Then choose **Undo** in the message. | The folder is deleted at once, with the message **Deleted folder** and the name. **Undo** brings it back. | |
| F7 | Right-click a folder with two connections and one sub-folder, choose **Delete Folder…**. Read the question. Choose **Keep contents**. Then **Undo**. Repeat and choose **Cancel**, then press **Esc**. | The question says **It contains 2 connections and 1 folder.** (the numbers match). **Keep contents** moves the items one level up. **Undo** restores all. **Cancel** and **Esc** change nothing. | |
| F8 | Repeat F7 with **Delete everything**. Then **Undo** within 6 seconds. | Everything comes back. The connections connect without asking for a password they had saved. | |
| F9 | Folder `Web` sets **Port** to `3390` in **Settings for everything in this folder**. Create `web01` in `Web` with no port. Open its form. Then set the port of `web01` to `4000` and choose **reset**. | The port field says **inherited from folder or Default**. After the change, the **reset** link is shown; after **reset**, the port follows the folder again (3390). A session of `web01` with no port of its own uses 3390. | |
| F10 | Open the folder form of `Web` and expand **Advanced**. | There is no **Allow old, insecure RDP security** switch in the folder form. There is no password field. | |
| F11 | In a connection form, enter the tags `Web, production, web` and save. Open the form of another connection, type `pro` in **Tags** and click the offered tag. | The first connection keeps `Web` and `production` (the second `web` is removed). The second form offers `production` as a small button. | |
| F12 | In quick connect, type `tag:web`, then `tag:`, then `tag:nothing`. Press **Enter** on the first result. | `tag:web` lists the tagged connections. `tag:` lists every tagged connection. `tag:nothing` shows **No connection has this tag.** and no **Connect to** row. | |
| F13 | With no connection saved, look at **All connections**. | The text is **Add or import a connection to see it here.** | |
| F14 | Make the window as small as the program allows. Open the folder form, the **Move to Folder** dialog and the import wizard. | All buttons (**Save**, **Cancel**, **Move**, **Import…**, **Done**) are visible and can be pressed. | |
| F15 | Open a sign-in dialog, type a password, press the undo shortcut in the password field. | The typed password does not come back from the undo history. | |

### Import

Use a file that you made in the source program with example data. Passwords you use in the test are
test passwords.

| ID | Step | Expected | Result |
|---|---|---|---|
| I1 | Make a mRemoteNG file with two folders (one folder inside the other), two RDP connections that inherit the port of a folder, and one SSH connection. Save it with **AES** and **GCM** and no master password. Import it (**Import…**, **mRemoteNG (confCons.xml)**). | The preview shows the folders and connections. The note says **1 SSH, VNC or other connection was skipped. FerroLink opens only Remote Desktop.** After the import, the inherited port is empty and follows the folder. | |
| I2 | Save the same file again with a master password. Import it: first with a wrong password, then with the right one. | The wrong one shows **This password does not open the file.** The right one opens the preview. | |
| I3 | Import a file saved with the old format (CBC) if you have one, or a file with Twofish. | The message says what to change in mRemoteNG, with the words **AES and GCM**. | |
| I4 | Make a Remote Desktop Connection Manager file (`.rdg`) with one group, a sub-group and two servers. Import it. | The group names become folders. The servers are in the right folder. | |
| I5 | Import one `.rdp` file, then import two files with the same name, using **Choose files…**. | One connection per file. The second file with the same name becomes `name (2)`. | |
| I6 | Import with **Save the N passwords from the file** not ticked (the default). Then look in the password store for `dev.ferrolink` entries before and after. | No new password entries. The box is not ticked by default. | |
| I7 | Import again with the box ticked. Look in the password store. | The result says **N passwords saved.** New entries exist. A connection that already had a password keeps it. | |
| I8 | Import the same file twice with **Skip connections that already exist** ticked. Then again with it cleared. | The second import with the box ticked says **Imported 0 connections. N already existed and were skipped.** and adds nothing. With the box cleared, the connections are added again. | |
| I9 | Choose **Import into** a folder, then import. | The connections are in that folder. A folder with the same name in the same place is merged, not doubled. | |
| I10 | Choose a text file that is not XML as an mRemoteNG file. Choose an `.rdp` file that is empty. | Messages: **The file is not valid XML.** and **None of the .rdp files could be read.**. The wizard stays open; **Back** and **Cancel** work. | |
| I11 | Open the import wizard on Windows and on macOS. Use **Choose file…** and check the file dialog shows the file type filter for the source. | The file dialog opens on both systems and the filter lists `.xml`, `.rdg` or `.rdp` files. | |
| I12 | Start an import with passwords while a previous password save is still running (only if you can make it slow). Look at **Import…**. | **Import…** is greyed out, with the tooltip **The passwords of the last import are still being saved.** | |

### Credentials

Use test accounts and test passwords only.

| ID | Step | Expected | Result |
|---|---|---|---|
| C1 | Open **Credentials…** (top bar). Choose **New Credential…**, enter name, `CORP\alice`, a test password and two lines of notes, **Save**. | The list shows the name, `CORP\alice`, the first note line and **Not used**. | |
| C2 | Edit it: change only the notes. Edit again: type a new password. | The notes change. A connection that uses it signs in with the new password. The old password is never shown. | |
| C3 | Add a second credential with the same name in other letters. Leave the password of a new one empty. | **A credential with this name exists already.** and **Enter the password.** | |
| C4 | Set **Default credential** on a folder. Connect to a connection in a sub-folder with **Sign-in** on **Inherit**. | No password prompt; the folder's user is used. The form reads **Inherit (name from folder …)**. | |
| C5 | On one connection in that folder choose a second credential, on another **Own login** with its own password. | Each signs in with its own choice. The others still use the folder's. | |
| C6 | On a connection with a saved own password, choose **Inherit**. | The form says the saved password is removed when you save. After **Save** the folder credential is used. **Cancel** changes nothing. | |
| C7 | Delete a credential that is used. | The question names the number of folders and connections. **Cancel** is the default. After **Delete** they inherit, and the password store entry is gone. | |
| C8 | Choose **Save & Connect** right after typing a new own password. | The session signs in with the new password. | |

### Text size, tree and favorites

| ID | Step | Expected | Result |
|---|---|---|---|
| G1 | Open the launcher, every dialog and the session action panel. | Text is larger than in 0.5.x. Nothing is cut off or overlaps, also at the smallest window size. | |
| G2 | Open and close folders with the arrow and with the name. | A tree with arrows, folder and computer icons and guide lines; the whole row is highlighted under the pointer. | |
| G3 | Press **+** on a folder line. | The connection form opens with that folder chosen; the folder does not open or close. | |
| G4 | Remove every star, then add one. | **Favorites** disappears completely and comes back. | |
| G5 | With a folder credential: change the password on the server, connect, sign in with the new password. Choose **Update credential**. | The bar names the credential and its use. The next connections using it sign in without a prompt. With **Save for this connection only**, only this one changes. | |
| G6 | Run `./test-run.sh`. | The newest test build starts with its own settings; new log lines appear until **Ctrl+C**. | |
| R1 | Windows, same account that saved the file: import a real `.rdg` with a credentials profile and passwords, tick **Save the N passwords from the file**. Connect. | The preview counts the credentials. **Credentials…** lists them. The connections sign in without asking. | |
| R2 | macOS: import the same file. Enter one credential's password in **Credentials…**, connect to two servers that use it. | No passwords are imported; the note says so. Both connections sign in with the credential. | |

### Windows and macOS

| ID | Step | Expected | Result |
|---|---|---|---|
| W1 | Run C1 to C8, F1 to F15 and I1 to I12 on Windows. Note any difference from macOS. | Same results. Note the differences. | |
| M1 | Run C1 to C8, F1 to F15 and I1 to I12 on macOS. Use **Cmd** where the text says **Ctrl**. | Same results. Note the differences. | |

### After the check

- Record every **F** in `docs/OPEN-TASKS.md`, section F, with the build number.
- Only the tester may mark an item accepted. Until then the status of V-010, V-013, V-014 and V-034 stays
  **built, not accepted by hand** (`docs/plan/STATUS.md`).
