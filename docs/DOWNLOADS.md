# Downloads

All versions are on the [releases page](https://github.com/PV-Electronic/ferrolink/releases); the newest is at
[releases/latest](https://github.com/PV-Electronic/ferrolink/releases/latest). Each file has a `.sha256` checksum.

| System | File | Notes |
| --- | --- | --- |
| macOS (Intel and Apple silicon) | `FerroLink-<version>-macos-universal.dmg` or `.zip` | contains `FerroLink.app` |
| Windows, 64-bit Intel/AMD | `FerroLink-<version>-windows-x64-setup.zip` | setup program, no administrator rights needed |
| Windows, 64-bit Intel/AMD, portable | `ferrolink-x86_64-pc-windows-msvc.zip` | program only |
| Windows on ARM | `ferrolink-aarch64-pc-windows-msvc.zip` | program only; not tested by hand |
| Linux, 64-bit Intel/AMD | `ferrolink-x86_64-unknown-linux-gnu.tar.gz` | not tested by hand |

## Install

- **macOS:** open the disk image and drag FerroLink onto Applications, or unpack the zip. The app is not notarised: allow
  it under **System Settings > Privacy & Security > Open Anyway**. More: [FerroLink on macOS](../manual/macos/README.md).
- **Windows:** unzip the setup zip and run the setup, or unpack the program zip into a folder you can write to.
  SmartScreen may warn: **More info**, then **Run anyway**. More: [FerroLink on Windows](../manual/windows/README.md).
- **Linux:** unpack the archive into a folder you can write to and start `ferrolink`. More:
  [FerroLink on Linux](../manual/linux/README.md).

## Check the download

```text
sha256sum -c <file>.sha256          # Linux
shasum -a 256 -c <file>.sha256      # macOS
Get-FileHash .\<file>               # Windows PowerShell, compare with the .sha256 file
```
