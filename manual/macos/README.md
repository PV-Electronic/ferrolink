# FerroLink on macOS

## Install

The [Releases page](https://github.com/PVAutomationAndAI/ferrolink/releases) has a zip: unpack it and move **FerroLink.app** to **Applications**. The disk image is
not on that page yet.

Open the disk image and drag **FerroLink** onto **Applications**. The app is not notarised yet: at
the first start of a downloaded copy, macOS blocks it. Allow it under **System Settings** >
**Privacy & Security** > **Open Anyway**.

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
- **Cmd+Ctrl+F** also switches full screen.
- In a session, **Cmd+Q**, **Cmd+H** and **Cmd+W** go to the remote computer.
- The session window's title bar has buttons for the security details and the action panel.
- Right-click the Dock icon of a session to disconnect.
