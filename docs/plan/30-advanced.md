# 30 — Advanced features (branch `advanced-features`)

Owner request, 2026-12-26. Order of work: the VNC client first.

| # | Feature | Steps | Status |
|---|---|---|---|
| 1 | Own VNC client, for macOS | a) protocol crate `ferrolink-vnc` b) connection type, form, session window, warning c) Mac keyboard d) performance | a) built, tested only against a fake server |
| 2 | Several sessions in one window (experimental, switch in Settings, off by default) | spike S7, then V-031 | todo |
| 3 | Terminal inside the app | V-024, V-033 | todo |
| 4 | Session: copy files, redirect a folder, audio | S2, V-020, V-021, V-022 | todo |
| 5 | German and accessibility | V-035, after the screens above | todo |

## VNC client

- `ferrolink-vnc` gives the same `SessionHandle` (commands, events, framebuffer) as the RDP engine, so the session
  window serves both.
- RFB 3.8. Authentication: Apple account (security type 30), VNC password (2), none (1, tests only).
- Encodings: ZRLE, CopyRect, Raw, DesktopSize and Cursor.
- **Security:** VNC is weak on an untrusted network. Screen and keys travel unencrypted, and the server's identity is
  not checked, so someone who can sit between the two machines can also get the Mac password. The app must warn before
  it connects and name the SSH tunnel as the safe way. No silent downgrade.
- To verify on a real Mac: the sign-in, which key symbols act as Command and Option, picture speed.

## Open questions

- Terminal: run the system `ssh` inside the app, or an own SSH library (`russh` must first resolve with IronRDP).
