# Registering `.rdp` files on Windows (per user)

The installer (T-032) writes these keys for the current user only, so no administrator rights
are needed. `<path>` is the folder that contains `ferrolink.exe`.

| Key (under `HKEY_CURRENT_USER`) | Value name | Type | Data |
|---|---|---|---|
| `Software\Classes\.rdp` | (Default) | REG_SZ | `FerroLink.rdp` |
| `Software\Classes\FerroLink.rdp` | (Default) | REG_SZ | `RDP connection` |
| `Software\Classes\FerroLink.rdp\shell\open\command` | (Default) | REG_SZ | `"<path>\ferrolink.exe" "%1"` |

The `%1` argument is the full path of the file that was double-clicked. The quotes around both
the executable and `%1` are required because paths may contain spaces.

Remove the three keys on uninstall (`reg delete HKCU\Software\Classes\FerroLink.rdp /f`, and
remove the `.rdp` default value only if it still reads `FerroLink.rdp`).

A later `ferrolink --register-rdp` command (not part of the MVP) would write the same keys.
