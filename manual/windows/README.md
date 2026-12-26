# FerroLink on Windows

## Install

The [Releases page](https://github.com/PV-Electronic/ferrolink/releases) has a zip with the program and a zip with the setup. For a portable
copy, unpack the program zip into a folder you can write to and start `ferrolink.exe`; `config` is then beside it.

To install, unzip the setup zip and run `FerroLink-<version>-setup-x64.exe`. No administrator rights are needed. The setup is not
signed yet, so Windows SmartScreen may warn: choose **More info**, then **Run anyway**, if you got
the file from a source you trust.

| Option | What it does |
|---|---|
| Start menu shortcut | FerroLink in the Start menu |
| Desktop shortcut | FerroLink on the desktop |
| Right-click menu | **Open with FerroLink** on `.rdp` files (Windows 11: under **Show more options**) |
| Open `.rdp` files with FerroLink | Double-click opens FerroLink instead of Remote Desktop Connection. If it does not, choose FerroLink once under **Open with** > **Always** |
| Add to PATH | Start `ferrolink` from any terminal (open a new one) |

## Where your data is

| What | Where |
|---|---|
| Connections and settings | `%LOCALAPPDATA%\Programs\FerroLink\config` |
| Log files | `%ProgramData%\FerroLink\logs` |
| Passwords | Windows Credential Manager |

An update or uninstall keeps the `config` folder. Delete it yourself if you no longer need it.

## Keys

The action keys are **Ctrl**. In the published version 0.5.172 a console window opens together
with FerroLink; closing it closes the program.
