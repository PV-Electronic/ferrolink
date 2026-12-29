# Mac Screen Sharing (VNC)

See and control the desktop of a Mac. This function is new and has not been tried against a real Mac yet.

## Prepare the Mac

On the Mac open **System Settings**, **General**, **Sharing** and switch on **Screen Sharing**.

## Connect

1. **New Connection…**, then **Protocol**: **Mac Screen Sharing (VNC)**.
2. Enter a name and the host. The port is 5900 unless you set another one.
3. Sign in with the name and password of an account on the Mac.

The picture is scaled to the window.

## It is not encrypted

VNC sends the screen and everything you type without encryption, and it does not check that the other side is your
Mac. Someone on the network can read the session and get your password. FerroLink warns before it connects.

Use an SSH tunnel on a network you do not fully trust. Switch on **Remote Login** on the Mac, run this in a terminal
and leave it open, then connect to the host `localhost` with port 5901:

```sh
ssh -L 5901:localhost:5900 user@your-mac
```

For a connection to `localhost` there is no warning. You can also switch the warning off for one connection with
**Connect without the encryption warning**.

For a shell on the Mac see [SSH terminal](ssh-terminal.md).
