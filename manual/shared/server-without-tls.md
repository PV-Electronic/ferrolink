# "Server only supports Standard RDP Security"

This server offers only the old RDP encryption. It cannot prove its identity to your computer, and
the encryption is weak: anyone between you and the server may be able to read your password and
everything you do. Use it only on a network you trust, and prefer changing the server.

To connect anyway, edit the connection and tick **Allow old, insecure RDP security**. It is off by
default. A connection with the switch saved connects without asking; otherwise FerroLink warns on
every attempt.

In quick connect, the same tick is shown under the field while the host is not a saved connection.
Ticking it and connecting saves the host as a connection with the switch on. The tick clears itself
after each connect, when you empty the field, and when you press **Esc**. It stays on when the host
name is not valid, so you can correct the name.

## Fix the server (recommended)

Keep console or other access to the server in case Remote Desktop stops working.

Windows, in PowerShell as administrator:

```powershell
Set-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp' -Name SecurityLayer -Value 2
```

```powershell
Set-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp' -Name UserAuthentication -Value 1
```

New connections normally pick up the change; if not, restart the Remote Desktop service or the server
at a convenient time.

If Group Policy overrides the values: *Computer Configuration → Administrative Templates → Windows
Components → Remote Desktop Services → Remote Desktop Session Host → Security*:
"Require use of specific security layer for remote (RDP) connections" = **SSL**, and "Require user
authentication for remote connections by using Network Level Authentication" = **Enabled**.

xrdp: in `/etc/xrdp/xrdp.ini` set `security_layer=tls`.

## A server with only older encryption

Some old servers, such as Windows Server 2012 R2, end the connection while encryption is being set
up, although Remote Desktop Connection Manager connects to them. Edit the connection and tick **Allow older TLS encryption**.

FerroLink then uses your operating system's encryption (TLS 1.2) for this connection. It is weaker
than the normal encryption, and the session shows **TLS 1.2 · older encryption**. The certificate
is checked and remembered as usual. The switch belongs to one connection only: folders, defaults,
imports and `.rdp` files never turn it on.
