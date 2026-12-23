# FerroLink user interface standard

This page holds the FerroLink specifics of the owner's global rule for Rust projects with a window.
The general screen rules (platform values, button order, focus, icons) are in
[design/ui-guidelines.md](design/ui-guidelines.md). The bottom bar of the launcher is in
[design/status-bar.md](design/status-bar.md). Open points found by this review are in
[OPEN-TASKS.md](OPEN-TASKS.md), section C (C30 to C44).

Status: the rules below are the target. The "Deviation" column lists where the code does not follow
them yet. Nothing here changes the program.

## 1. Menus and bars

Texts are as they appear on screen. Source files are in `crates/ferrolink-ui/src/`.

| Place | Entries | Source |
|---|---|---|
| Launcher, menu of a saved connection | Connect; Connect as Admin; Edit…; More (Duplicate; Copy Hostname; Forget Saved Password); Delete | `launcher/lists.rs`, tables `MENU_BEFORE_MORE`, `MENU_MORE_ITEMS`, `MENU_AFTER_MORE` |
| Launcher, menu of a saved connection, submenu More | Duplicate; Copy Hostname; Move to Folder…; Forget Saved Password | `launcher/lists.rs`, `MENU_MORE_ITEMS` |
| Launcher, menu of a folder | Add New Connection…; New Folder…; Edit Folder…; separator; Delete Folder (empty) or Delete Folder… (with contents) | `launcher/tree.rs`, `FOLDER_MENU_BEFORE`, `folder_delete_label` |
| Launcher, All connections line | Heading; small button New Folder… (starts a top-level folder); small button Import… (opens the import wizard; greyed with the tooltip "The passwords of the last import are still being saved." while passwords are saved) | `launcher/tree.rs`, `header` |
| Launcher, empty list | Add or import a connection to see it here. | `launcher/tree.rs`, `section` |
| Import wizard | Title Import connections; source choices mRemoteNG (confCons.xml), Remote Desktop Connection Manager (.rdg), .rdp files; Choose file… / Choose files…; Back; Cancel; Open; Import N connections; Done | `dialogs/import_wizard.rs` |
| Folder form | Title New folder or Edit folder; Save; Cancel; inline question Discard your changes? with Keep editing and Discard changes | `dialogs/folder_form.rs` |
| Credentials window | Title Credentials; New Credential…; Edit…; Delete; Close; form titles New credential and Edit credential with Save and Cancel; delete question with Cancel (default) and Delete. Opened from the top action bar; on macOS also from the FerroLink menu | `dialogs/credentials.rs`, `dialogs/credential_form.rs` |
| Move to Folder dialog | Title Move to Folder; Cancel; Move | `dialogs/move_dialog.rs` |
| Launcher, question of a folder with contents | Delete the folder “name”?; Delete everything; Keep contents; Cancel | `launcher/folder_question.rs` |
| Launcher, Recent row menu | Remove from recent | `launcher/lists.rs` |
| Launcher, Recent row buttons | star (favorite), pencil (Edit…), trash (Remove from recent); Clear recent | `launcher/lists.rs`, `widgets/icon.rs` |
| Launcher, top action bar (all systems) | New Connection… (Ctrl/Cmd+N); Credentials… (not in public mode); Settings… (Ctrl/Cmd+,) | `launcher/action_bar.rs` |
| Launcher, status bar (Windows and Linux) | About; info text (for example "3 connections · 1 favorite") | `launcher/status_bar.rs` |
| macOS menu bar | FerroLink menu: About (first item of the app menu), Settings…; File: New Connection | `platform/macos.rs` |
| macOS, Dock menu of a session | Disconnect | `platform/macos.rs` |
| macOS, title bar of a session | Security details; Hide or show the action panel | `platform/macos.rs` |
| Session action panel | Ctrl+Alt+Del; Clipboard: on / off; Smart sizing: on / off; Full screen / Exit full screen; Zoom out; zoom percent; Zoom in; Disconnect; Security details (not in the macOS title bar); RTT (text only) | `session/overlay.rs`, `toolbar_row` |
| Session panel toggle | Hide action panel / Show action panel | `session/overlay.rs`, `toggle_label` |
| Session bars | Cancel (while connecting); Save / Not now / Never for this host; Reconnect / Close | `session/mod.rs`, `session/save_bar.rs` |
| Connection form, question | Keep editing / Discard changes | `dialogs/connection_form.rs` |

## 2. Rules and how each is checked

"Test" names a unit test that checks the rule. "By review" means the reviewer checks it.

| Rule | FerroLink | Check | Deviation |
|---|---|---|---|
| A menu has at most 6 direct entries; a submenu has 2 to 6 | Saved-connection menu: 5 direct entries (More counts as one), More has 3 | Test `context_menu_follows_the_menu_rules` | None |
| Every command once in the menu | Yes for the saved-connection menu | Test `context_menu_follows_the_menu_rules` | The Recent row menu is not in that test |
| Every command also in the command palette | FerroLink has no command palette | By review | Not applicable |
| Entries that cannot run are greyed | Session smart sizing and zoom buttons are grey, with a reason on hover. Launcher menu entries are never greyed | Test `smart_and_zoom_availability`; the rest by review | C35 |
| Menu text: verb first, Title Case, … only when a dialog follows | Saved-connection menu passes the test; "Edit…" is the only entry with "…" | Test `context_menu_follows_the_menu_rules` | "Remove from recent" is sentence case (C32) |
| Same command, same text everywhere | "New Connection" (macOS menu) and "New Connection…" (bar) | By review | C33 |
| A bar shows 3 to 5 commands in at most 3 groups | Launcher bar: 3 commands. Session panel: 8 commands in one row | By review | C30 |
| Bar text is at most 11 characters | Over 11: "Ctrl+Alt+Del" (12), "Clipboard: off" (14), "Smart sizing: off" (17), "Exit full screen" (16), "Security details" (16), "Hide action panel" (17), "New Connection…" (15) | By review | C31 |
| A bar never shows messages or errors | Launcher bar shows only the info text. The session shows errors in a bar at the bottom | By review | C34 |
| Icons have one meaning and a tooltip; a switch says on or off | Icon buttons have tooltips. The star says "Add to favorites" or "Remove from favorites", not on or off | By review | C39 |
| A short success note goes to the status bar | The launcher shows "Saved password removed" as a toast | By review | C34 |
| Errors and long notes go to an info bar above the status bar | The launcher shows errors as toasts | By review | C34 |
| An error says what and where | Save and delete errors say what failed ("Could not save: …"). Line and column do not apply | By review | None |
| A function that cannot run says why and changes nothing | "Edit…", "New" and "Settings" do nothing and say nothing while a dialog is open | By review | C35 |
| Dialogs are centred, have OK and Cancel, and remember the last choice | Forms are centred (checked by review, not by test). The discard question is a bar inside the form, not a dialog. The defaults page has no discard question | By review | C37, C40 |
| Delete is undoable (a toast with Undo) | Connection delete shows "Deleted …" with Undo; passwords are removed only after Undo ends. Tests `undo_keeps_secrets` and `delete_purges_secrets_after_undo_expires` | Tests named | None |
| Destructive without undo is asked first | "Forget Saved Password" has no question and no Undo | By review | C36 |
| Folder menu: at most 6 direct entries | 4 direct entries (Add New Connection…, New Folder…, Edit Folder…, Delete Folder or Delete Folder…); no submenu | Test `folder_menus_follow_the_menu_rules` | None |
| Every command once in its menu | Folder menu: each command once. Move to Folder… is in the More submenu of a connection, once | Test `folder_menus_follow_the_menu_rules`; the connection menu by review | None |
| Entries that work on the whole document stay enabled | Folder menu entries are never greyed | By review | None |
| Delete of a folder with contents is asked first, and Undo is offered | Folder question: Keep contents, Delete everything, Cancel (Cancel is the default, Enter and Esc). Empty folder: Delete Folder at once, with Undo | By review | None |
| Same command, same text everywhere | "New Folder…" on the All connections line and in the folder menu. The folder form title "New folder" is a dialog title (sentence case, as the other dialog titles) | Test `folder_menus_follow_the_menu_rules`; the button by review | None |
| Bar text at most 11 characters | "New Folder…" (11), "Import…" (7) | By review | None |
| Dialogs: one question, centred, OK and Cancel | Folder form and Move to Folder: Save or Move and Cancel. The import wizard has steps and Back, Cancel, Open, Import, Done | By review | C40 (folder form uses an inline discard question, as the connection form does) |

## 3. Where the rules disagree

- **Case of buttons.** `design/ui-guidelines.md` says buttons are sentence case. The owner's rule says
  Title Case for menu text. Menu text and button text are different places, but the same command
  appears in both (see C33). Owner to decide.
- **Full screen shortcut.** `design/ui-guidelines.md` lists ⇧⌘F for macOS. The code
  (`session/window.rs`, `is_fullscreen_shortcut`) and the manual use Cmd+Ctrl+F, and Ctrl+Alt+Enter
  everywhere else. The design table is not changed here (C38).
- **Where questions appear.** `design/ui-guidelines.md` says questions use `egui::Modal`. The discard
  question is an inline bar in the form (C40).
- **Messages in the launcher.** `design/status-bar.md` says the launcher still uses toasts for Undo
  and failures. This is the same deviation as in section 2 (C34), not a second rule.

## 4. Review checklist

Use this for every change to a menu, a bar, a dialog or a message.

- [ ] Menu and bar texts are taken from one table in the code, and each text is listed in section 1.
- [ ] Each command appears once in each menu, and the same text is used everywhere.
- [ ] Menu text is verb first, Title Case; "…" only where a dialog follows.
- [ ] A bar has 3 to 5 commands and texts of at most 11 characters.
- [ ] Greyed entries have a reason on hover; a function that cannot run says why.
- [ ] Icon-only buttons have a tooltip; a switch shows its state in the tooltip.
- [ ] Short notes go to the status bar; errors go to an info bar.
- [ ] Destructive actions have Undo, or are asked first.
- [ ] Manual, release notes and this page are updated in the same change.
