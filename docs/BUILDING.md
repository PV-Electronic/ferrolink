# Building from source

```sh
cargo build --release      # target/release/ferrolink
cargo run -p ferrolink     # development run
```

rustup installs the Rust version pinned in `rust-toolchain.toml`. Full setup, tool versions and agent workflow:
[ONBOARDING.md](ONBOARDING.md).

## System requirements

| System | Needed |
| --- | --- |
| macOS | Xcode command line tools, CMake |
| Windows | Visual Studio 2022 Build Tools (C++), CMake, NASM |
| Linux (Debian/Ubuntu) | `build-essential pkg-config cmake libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libdbus-1-dev libasound2-dev libssl-dev mesa-vulkan-drivers` |

## Checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cargo audit
```

## Try a build by hand

`./test-run.sh` (macOS, Linux) or `test-run.ps1` (Windows) starts the newest test build with its own settings folder and
follows the log.
