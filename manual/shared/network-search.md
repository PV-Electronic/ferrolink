# Search the network

Find computers on your own network when you do not know their address.

## Search

1. Choose **Search Network…** in the bar at the top, then **Search**.
2. The list shows each computer with what it offers: **RDP**, **Mac Screen Sharing** or **SSH**.
3. Choose one and press **Add Connection…**. The form opens with the name, address and protocol filled in.

**Stop** or `Esc` ends the search.

## What it does

- It listens for computers that announce themselves (Bonjour).
- It tries the ports 3389, 5900 and 22 on every address of your local network. Nothing is sent, and nothing
  outside private address ranges is touched. VPN connections are left out, and at most 1024 addresses per network are tried.
- It only runs when you press **Search**.

In a company network, ask before you use it: security tools may report a port search.

## Nothing found?

The computer must be awake, with Remote Desktop, Screen Sharing or Remote Login switched on. macOS asks once whether
FerroLink may use your local network: allow it (**System Settings**, **Privacy & Security**, **Local Network**).
Windows may ask about its firewall.
