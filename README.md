# FerroLink

by PV-Electronic. Cross-platform RDP client and connection manager for sysadmins — pure Rust, built on [IronRDP](https://github.com/Devolutions/IronRDP). macOS, Windows, Linux. Drop-in `mstsc` command-line replacement.

**Status: early development.** See the [release notes](docs/RELEASE-NOTES.md) for what works and what does not.

## Download

Release binaries are on the **[Releases page](https://github.com/PVAutomationAndAI/ferrolink/releases)**; the newest one is always at [releases/latest](https://github.com/PVAutomationAndAI/ferrolink/releases/latest).

| System | File |
|---|---|
| macOS (Apple silicon and Intel) | `FerroLink-<version>-macos-universal.dmg` (disk image) or `FerroLink-<version>-macos-universal.zip` (the app) |
| Windows, x64 | `FerroLink-<version>-windows-x64-setup.zip` (the setup) or `ferrolink-x86_64-pc-windows-msvc.zip` (standalone exe) |
| Windows, ARM64 | `ferrolink-aarch64-pc-windows-msvc.zip` |
| Linux, x64 | `ferrolink-x86_64-unknown-linux-gnu.tar.gz` |

Each file comes with a `.sha256` checksum. The builds are not notarised or signed by a publisher, so macOS and Windows warn at the first start. How to install: [manual](manual/README.md).

- **New here? Start with [docs/ONBOARDING.md](docs/ONBOARDING.md)** — prerequisites, setup, how we work, where the open tasks are.
- Open tasks: [docs/plan/STATUS.md](docs/plan/STATUS.md)
- Architecture and decisions: [docs/plan/00-overview.md](docs/plan/00-overview.md)
- Contributor rules: [AGENTS.md](AGENTS.md)

## Build

Needs Rust (pinned in `rust-toolchain.toml`) and the system tools listed in [docs/ONBOARDING.md](docs/ONBOARDING.md).

```sh
cargo build --workspace
cargo run -p ferrolink
```

Checks (also run by CI on Linux, Windows and macOS):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cargo audit
```

## Layout

| Path | Content |
|---|---|
| `apps/ferrolink` | the binary |
| `crates/ferrolink-core` | data model, settings, store, .rdp files, display math |
| `crates/ferrolink-cli` | command-line parsing |
| `crates/ferrolink-secrets` | credential storage |
| `crates/ferrolink-transport` | TCP, TLS, certificate pinning, proxies |
| `crates/ferrolink-session` | IronRDP session engine |
| `crates/ferrolink-ui` | egui screens and widgets |

## Authors

P. Groner, with support from Claude Code. See [AUTHORS.md](AUTHORS.md).

## Licence and legal

- [MIT licence](LICENSE), Copyright (c) 2026 PV-Electronic. The software is provided "as is", without warranty of any kind.
- Dependencies and their licences: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
- [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)
- Microsoft, Windows, Remote Desktop and `mstsc` are trademarks of the Microsoft group of companies. Apple and macOS are trademarks of Apple Inc. Linux is a trademark of Linus Torvalds. Other names belong to their owners and are used only to describe compatibility. FerroLink is an independent project, not affiliated with or endorsed by any of them.

## Manual

User documentation, help and FAQ: [manual/](manual/README.md).
