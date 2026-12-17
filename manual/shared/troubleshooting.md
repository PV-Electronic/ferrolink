# Help with problems

The bar in the session window says what went wrong; **Details** is the technical cause.

| Message | What to do |
|---|---|
| The host name was not found | Check the spelling, your DNS and your VPN |
| The connection was lost or could not be made | Check that the server is on, reachable and allows Remote Desktop on that port |
| Sign-in failed | Check user name, domain and password |
| The server ended the connection while encryption was being set up | The server probably supports only older encryption, which FerroLink does not offer. Ask your administrator to update it or give Remote Desktop an ECDSA certificate |
| The server offers only Standard RDP Security | See [Servers with old security](server-without-tls.md) |
| The server does not support the post-quantum key exchange | The connection requires it; change that setting or update the server |

## Log files

One file per program run, kept for 7 days. Where it is depends on your system: see the page for
[Windows](../windows/README.md), [macOS](../macos/README.md) or [Linux](../linux/README.md).
Passwords are never written to a log. Logs do contain host names; check before you send one.
