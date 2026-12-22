# Test lab guide

This guide covers the tests that need a live RDP server, the xrdp container that stands in
for one, the Windows servers for the manual matrix, and the CI job.

Nothing in this guide may contain a real host name, user name or password. Credentials always
come from the environment and are throwaway.

## 1. What runs where

| Test | Where it lives | Needs | Run by |
|---|---|---|---|
| Default tests (`cargo test --workspace`) | all crates | nothing | CI on Linux, Windows, macOS (`integration.yml`, `ci.yml`) |
| `connect_xrdp_session_flow` | `crates/ferrolink-session/tests/xrdp.rs` | xrdp container, 4 variables | CI job `xrdp` (Linux), or you |
| `connect_xrdp` | `crates/ferrolink-session/tests/connect.rs` | xrdp container, 4 variables | you |
| `legacy_session_reaches_the_desktop_and_survives_key_updates`, `probe_recognises_a_standard_security_server` | `crates/ferrolink-transport/tests/rdpsec_xrdp.rs` | xrdp with `security_layer=rdp`, 5 variables | you (`spikes/s8/xrdp/run-tests.sh`) |
| Manual matrix (section 5) | this file | Windows servers, GUI | you |

All lab tests are marked `#[ignore = "needs lab server"]`. A plain `cargo test` skips them.

## 2. The four variables (xrdp session tests)

| Variable | Meaning | Example |
|---|---|---|
| `FERROLINK_XRDP_HOST` | host of the server | `127.0.0.1` |
| `FERROLINK_XRDP_PORT` | RDP port | `13389` |
| `FERROLINK_XRDP_USER` | throwaway user created in the container | `rdptest` |
| `FERROLINK_XRDP_PASSWORD` | throwaway password for that user | generated, see below |

`connect_xrdp_session_flow` (in `xrdp.rs`) skips with a message when one of them is missing.
`connect_xrdp` (in `connect.rs`) panics when one is missing, so set all four before you run it.

`rdpsec_xrdp.rs` additionally reads `FERROLINK_XRDP_EXPECT_BITS` (0, 40, 56 or 128). Its
`spikes/s8/xrdp/run-tests.sh` sets it for you.

Generate a throwaway password in your shell. Do not write it to a file in the repository:

```sh
export FERROLINK_XRDP_HOST=127.0.0.1 FERROLINK_XRDP_PORT=13389
export FERROLINK_XRDP_USER=rdptest
export FERROLINK_XRDP_PASSWORD="t$(openssl rand -hex 16)"
```

## 3. The xrdp container

The container image is built from `spikes/s1/xrdp/Containerfile` (Debian trixie, xrdp 0.10.1,
TLS only, no NLA). `entrypoint.sh` creates the user from `XRDP_USER` and `XRDP_PASSWORD` when the
container starts, so no credential is in the image. It also makes a new self-signed certificate
on every start, like a fresh Windows host, so the first connection gets `TrustRequired`.

Podman (macOS: start the machine first with `podman machine start`):

```sh
podman build -t ferrolink-s1-xrdp -f spikes/s1/xrdp/Containerfile spikes/s1/xrdp
podman run -d --rm --name xrdp-lab \
  -e XRDP_USER -e XRDP_PASSWORD \
  -p 127.0.0.1:13389:3389 ferrolink-s1-xrdp
```

Docker is the same with `docker`. Wait a few seconds, then run the tests:

```sh
cargo test --locked -p ferrolink-session --test xrdp -- --ignored
cargo test --locked -p ferrolink-session --test connect -- --ignored connect_xrdp
```

Stop the container when you are done:

```sh
podman stop xrdp-lab
```

Do not set `XRDP_XEV=1` unless you check input with `xev`. It logs the keys typed in the session.

### Standard RDP Security (`security_layer=rdp`)

The legacy tests need xrdp to offer only Standard RDP Security. `spikes/s8/xrdp/run.sh` changes
`xrdp.ini` before it starts xrdp, with the crypt level as its first argument (`none`, `low`,
`medium` or `high`). Use it instead of the plain run command above:

```sh
export XRDP_USER=rdptest XRDP_PASSWORD="t$(openssl rand -hex 16)"
spikes/s8/xrdp/run.sh high 13489
FERROLINK_XRDP_HOST=127.0.0.1 FERROLINK_XRDP_PORT=13489 \
FERROLINK_XRDP_USER=$XRDP_USER FERROLINK_XRDP_PASSWORD=$XRDP_PASSWORD \
FERROLINK_XRDP_EXPECT_BITS=128 \
  cargo test --locked -p ferrolink-transport --test rdpsec_xrdp -- --ignored --nocapture --test-threads=1
podman stop s8-xrdp
```

To run all four levels in one go: `spikes/s8/xrdp/run-tests.sh none low medium high`.
It starts and stops the container `s8-xrdp` itself. Expected bits: `none` 0, `low` and `medium`
40, `high` 128 (`LOW_BITS` overrides the 40 for `low`).

### Known xrdp 0.10.1 crash on resize

xrdp 0.10.1 (Debian trixie) can kill its session child with SIGSEGV when a display resize arrives
while the server is busy, for example during a flood of mouse moves in a running terminal. The
client then reports `read: not enough bytes` or a closed stream. This is a bug in xrdp, not in
FerroLink. It also happens without any FerroLink code in the path. See `docs/notes/S8.md`,
section "Cause of the xrdp crash". The automated tests therefore resize once, from an idle
desktop, and do not flood. If a resize test fails with a disconnect, check `docker logs` or
`podman logs` for `terminated unexpectedly with signal SIGSEGV` before you suspect the client.

## 4. The CI job

`.github/workflows/integration.yml` has two jobs:

- `default-tests` runs `cargo test --locked --workspace` on Ubuntu, Windows and macOS. It does not
  need any secret and does not run the ignored tests.
- `xrdp` runs on Ubuntu. It makes throwaway credentials for each run (masked in the log, never
  stored), builds the container from `spikes/s1/xrdp`, starts it as a job step, waits for port
  13389, runs `connect_xrdp_session_flow`, and removes the container in a final step. It uses no
  repository secrets.

The workflow has not run on GitHub yet (see the hand-off note for T-030).

## 5. Manual matrix

Fill in each cell with `pass`, `fail` (add the issue number) or `n/a`, with the date and the
FerroLink commit. The checks come from the tasks that own them (connect: T-020/T-029; NLA: T-020;
clipboard: T-021; resize and scale: T-021/T-024; full screen: T-022; certificate change: T-023).

Checks:

- **connect**: the session reaches the desktop and shows a frame.
- **NLA**: the connection uses NLA (`SecurityInfo.nla` is true).
- **admin session**: connects with `/admin` (`mstsc /admin` behaviour).
- **32/16-bit**: the picture has correct colours at 32 bit and at 16 bit.
- **keyboard US/DE**: the typed text is right with the US and the German layout.
- **clipboard**: text copied on each side arrives on the other side.
- **resize**: the window size change resizes the remote desktop.
- **scale**: 100%, 150% and 200% render sharp and at the right size.
- **full screen**: full screen on and off without losing the connection.
- **cert change warning**: after the server certificate changes, FerroLink warns before it connects.

### Client macOS

| Server | connect | NLA | admin session | 32/16-bit | keyboard US/DE | clipboard | resize | scale | full screen | cert change warning |
|---|---|---|---|---|---|---|---|---|---|---|
| Windows Server 2016 | | | | | | | | | | |
| Windows Server 2019 | | | | | | | | | | |
| Windows Server 2022 | | | | | | | | | | |
| Windows Server 2025 | | | | | | | | | | |
| Windows 11 | | | | | | | | | | |

### Client Windows

| Server | connect | NLA | admin session | 32/16-bit | keyboard US/DE | clipboard | resize | scale | full screen | cert change warning |
|---|---|---|---|---|---|---|---|---|---|---|
| Windows Server 2016 | | | | | | | | | | |
| Windows Server 2019 | | | | | | | | | | |
| Windows Server 2022 | | | | | | | | | | |
| Windows Server 2025 | | | | | | | | | | |
| Windows 11 | | | | | | | | | | |

### Client Linux X11

| Server | connect | NLA | admin session | 32/16-bit | keyboard US/DE | clipboard | resize | scale | full screen | cert change warning |
|---|---|---|---|---|---|---|---|---|---|---|
| Windows Server 2016 | | | | | | | | | | |
| Windows Server 2019 | | | | | | | | | | |
| Windows Server 2022 | | | | | | | | | | |
| Windows Server 2025 | | | | | | | | | | |
| Windows 11 | | | | | | | | | | |

### Client Linux Wayland

| Server | connect | NLA | admin session | 32/16-bit | keyboard US/DE | clipboard | resize | scale | full screen | cert change warning |
|---|---|---|---|---|---|---|---|---|---|---|
| Windows Server 2016 | | | | | | | | | | |
| Windows Server 2019 | | | | | | | | | | |
| Windows Server 2022 | | | | | | | | | | |
| Windows Server 2025 | | | | | | | | | | |
| Windows 11 | | | | | | | | | | |

## 6. Preparing a Windows server

Run these in an elevated PowerShell on the server. Use a test account, never a personal one.

Enable Remote Desktop and its firewall rules:

```powershell
Set-ItemProperty 'HKLM:\System\CurrentControlSet\Control\Terminal Server' -Name fDenyTSConnections -Value 0
Enable-NetFirewallRuleGroup -ResourceID '@FirewallAPI.dll,-28752'
```

Require NLA (`UserAuthentication` 1). For the "no NLA" rows set it to 0 and expect the client to
fall back to TLS only:

```powershell
Set-ItemProperty 'HKLM:\System\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp' -Name UserAuthentication -Value 1
```

Do not force a colour depth with group policy. The 16-bit rows depend on what the client asks
for.

Swap in a self-signed certificate to test the certificate change warning. Create the certificate,
then bind it to RDP. The new thumbprint must differ from the one FerroLink pinned:

```powershell
$cert = New-SelfSignedCertificate -DnsName 'lab-server.invalid' -CertStoreLocation Cert:\LocalMachine\My
$thumb = $cert.Thumbprint
$bytes = for ($i = 0; $i -lt $thumb.Length; $i += 2) { [byte]::Parse($thumb.Substring($i, 2), 'HexNumber') }
Set-ItemProperty 'HKLM:\System\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp' -Name SSLCertificateSHA1Hash -Value ([byte[]]$bytes)
Restart-Service TermService -Force
```

Use a host name in `-DnsName` that is not your real one. Remove the certificate after the test
with `Remove-Item Cert:\LocalMachine\My\$thumb`.

## 7. Manual check against a Windows host (session flow test)

The default and lab tests connect from one client to one server. For a manual check of a server
that you cannot reach from CI, use the same four variables with `connect_xrdp_session_flow` and
the Windows host in `FERROLINK_XRDP_HOST`. Do not commit the host, the user or the password.
