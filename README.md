<p align="center"><img src="manual/images/app-icon.png" width="96" alt="FerroLink icon"></p>

# FerroLink

**Your remote desktops and their sign-ins in one place.** A connection manager and RDP client for people who look after
many servers. Written in Rust on [IronRDP](https://github.com/Devolutions/IronRDP), for Windows, macOS and Linux.
Free and open source (MIT). By PV-Electronic.

[**Download the latest release**](https://github.com/PV-Electronic/ferrolink/releases/latest) · [User manual](manual/README.md) ·
[All downloads and install steps](docs/DOWNLOADS.md)

## What's new in 0.9.182

- **Backup and restore.** Connections, credentials or both in one file; credentials are encrypted with your password.
- **Shared credentials.** Turn saved logins into shared ones, see what uses each, set a default on a folder.
- **SSH terminal.** One click opens `ssh` in your own terminal, with a script that sets up OpenSSH on Windows Server.
- **Folders, tags and import** from mRemoteNG, Remote Desktop Connection Manager and `.rdp` files.
- **Older servers** such as Windows Server 2012 R2, with a switch per connection.

All changes: [release notes](docs/RELEASE-NOTES.md).

## What sets FerroLink apart

| | What you get |
| --- | --- |
| **One sign-in for many servers** | Shared credentials with notes; a folder can have a default credential that its connections inherit. |
| **Bring your list with you** | Import from mRemoteNG, Remote Desktop Connection Manager (`.rdg`) and `.rdp` files, with a preview first. |
| **Folders that carry settings** | A tree of folders and tags; a connection uses its own value, then its folder's, then the defaults. |
| **Careful with secrets** | Passwords go to Keychain, Windows Credential Manager or Secret Service, never into FerroLink's files. |
| **Certificates you see** | A new or changed server certificate is shown to you before anything about your password is sent. |
| **Backup and restore** | Connections, credentials or both in one file; credentials are encrypted with your password. |
| **Also a command line** | One click opens `ssh` in your own terminal. |
| **Starts like `mstsc`** | `ferrolink /v:server01 /f`, `/admin`, `/public` and `.rdp` files. |

> **Status:** early development, on the way to 1.0. Linux and Windows are little tried by hand. The macOS builds are
> signed and notarised. Windows builds are not publisher-signed, so Windows asks for confirmation at first start.

## Also in the box

- **Sessions.** One window per server, an action panel with Ctrl+Alt+Del, clipboard, zoom and full screen.
- **Old servers.** Switches per connection for old RDP security and older TLS, off by default, with a warning.
- **Launcher.** Quick connect, favorites, recent list, search by tag, delete with Undo.
- **No background traffic.** It looks for a new version only when you press the button.

## Quick start

| | |
| --- | --- |
| Quick connect | `Ctrl+K`, type a host, `Enter` |
| New connection | `Ctrl+N` |
| Edit / favorite / delete the selected connection | `Ctrl+E` / `Ctrl+D` / `Delete` |
| Settings | `Ctrl+,` |
| Full screen in a session | `Ctrl+Alt+Enter` |

On macOS read `Cmd` for `Ctrl`; see [all shortcuts](manual/shared/shortcuts.md).
Command line: `ferrolink --help` lists all options.

## Documentation

- [User manual](manual/README.md)
- [Downloads and install steps](docs/DOWNLOADS.md)
- [Building from source](docs/BUILDING.md) and [onboarding](docs/ONBOARDING.md)
- [Releasing](docs/RELEASING.md) and [testing](docs/testing/release-check.md)
- [Plan and architecture](docs/plan/00-overview.md), [task status](docs/plan/STATUS.md), [contributing rules](CONTRIBUTING.md)
- [Documentation standard](docs/DOCUMENTATION.md)
- [Release notes](docs/RELEASE-NOTES.md), [Contributing](CONTRIBUTING.md), [Security](SECURITY.md)

## Build

```sh
cargo build --release      # target/release/ferrolink
cargo test --workspace
```

The Rust version is pinned in `rust-toolchain.toml`. System libraries: [docs/BUILDING.md](docs/BUILDING.md).

## Version numbers

`0.9.<build>` until 1.0: the build number grows by one with every commit. `BUILD` holds it; `scripts/bump-build.py` and the
pre-commit hook in `.githooks/` keep the crate version in step.

## Licence

MIT, see [LICENSE](LICENSE), Copyright (c) 2026 PV-Electronic. The software is provided "as is", without warranty.
Third-party components and their licences: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
Author: P. Groner, supported by [Claude Code](https://claude.com/claude-code). Contact:
[info@pv-groner.ch](mailto:info@pv-groner.ch).

Microsoft, Windows, Remote Desktop and `mstsc` are trademarks of the Microsoft group of companies. Apple and macOS are
trademarks of Apple Inc. Linux is a trademark of Linus Torvalds. Other names belong to their owners and are used only to
describe compatibility. FerroLink is an independent project, not affiliated with or endorsed by any of them.
