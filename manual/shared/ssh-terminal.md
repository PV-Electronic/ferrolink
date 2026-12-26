# SSH terminal

Click the console icon on a connection's row, or right-click it and choose **Open SSH Terminal**. FerroLink starts `ssh` in your own
terminal, so keys and fonts work as they always do there:

- Windows: a new tab in Windows Terminal, or a console window without it.
- macOS: the application that opens `.command` files, normally Terminal.
- Linux: the terminal in `TERMINAL`, else the first one found.

`ssh` asks for the password itself, or uses your SSH key. FerroLink does not pass its saved
password to it. The server needs an SSH server, such as OpenSSH Server on Windows.

The user name is **SSH user** (under **Advanced**), else the user of the connection's login. The
port is **SSH port**, 22 unless changed.

## Highlights

- Opens `ssh` in your own terminal with one click.
- Your keys and terminal settings work as usual.
- FerroLink does not pass a saved password to it.
- Includes a script to set up OpenSSH on Windows Server.

## Set up the server (Windows Server 2012 to 2025)

In FerroLink choose **Help…**, then **Copy Script** (or right-click a connection, **More**,
**Copy SSH Setup Script**). On the server, open PowerShell as administrator, paste and press Enter.

The script adds OpenSSH Server (the Windows feature on 2019 and newer, else Microsoft's package from
GitHub, installed only if its programs are signed by Microsoft), starts it and opens port 22. Set
`$AllowFrom` to your own addresses on a server reachable from the internet. Without internet on the
server, copy `OpenSSH-Win64.zip` to it and put its path in `$ZipPath`. The script is also in
`scripts/server/setup-ssh-server.ps1`.
