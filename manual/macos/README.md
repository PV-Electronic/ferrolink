# FerroLink on macOS

## Install

The [Releases page](https://github.com/PV-Electronic/ferrolink/releases) has a disk image and a zip. Open the disk image and drag
**FerroLink** onto **Applications**, or unpack the zip and move **FerroLink.app** there. The app and the disk image are
signed and notarised by Apple, so macOS only asks you to confirm that you want to open a downloaded copy.

## Where your data is

| What | Where |
|---|---|
| Connections and settings | `~/Library/Application Support/FerroLink/config` |
| Log files | `~/Library/Logs/FerroLink` |
| Passwords | Keychain |

For a portable copy, put a folder named `config` beside `FerroLink.app`.

## Saved passwords

macOS may ask to use a saved password. Enter your Mac password and choose **Always Allow**.

## Keys and menus

- **Cmd** is the action key: **Cmd+N**, **Cmd+,**, **Cmd+K**.
- The key labelled **delete** removes the selected connection, like **Delete** on other systems. It
  does nothing while you type in a text box.
- **New Connection** is in the **File** menu, and **Settings…** is in the FerroLink menu.
- **Cmd+Ctrl+F** also switches full screen.
- In a session, **Cmd+Q**, **Cmd+H** and **Cmd+W** go to the remote computer.
- The session window's title bar has buttons for the security details and the action panel.
- Right-click the Dock icon of a session to disconnect.
