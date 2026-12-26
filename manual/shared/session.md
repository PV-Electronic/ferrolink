# The session window

## Highlights

- One window for each server.
- An action panel for **Ctrl+Alt+Del**, clipboard, zoom and full screen.
- **Ctrl+Alt+Enter** switches full screen.
- A new or changed certificate is shown before you sign in.

## Action panel

The panel offers **Ctrl+Alt+Del**, clipboard on or off, smart sizing, full screen, zoom and
**Disconnect**. Drag it by the dots to move it, and hide it when you do not need it. The button
that hides it says **Hide action panel**; when the panel is hidden, it says **Show action panel**.

FerroLink remembers whether you hid the panel and where you moved it, and uses that for the next
session. A session started with `/public` remembers nothing.

A button that cannot work now is grey. Hold the pointer over it to read why.

- **Smart sizing** is grey when the server cannot change the screen size, or when the connection
  uses a fixed size.
- The zoom buttons are grey only when the server cannot change the screen size.

## Connecting

While the connection is made, the window shows **Connecting to** the server name and one step:
**Looking up the server**, **Contacting the server**, **Securing the connection**, **Signing in** or
**Starting the session**. Press **Cancel** or **Esc** to stop. Once the connection is up, **Esc**
goes to the remote computer.

## Full screen

**Ctrl+Alt+Enter** switches full screen on and off.

## Picture size

With **smart sizing** the remote picture fits the window. Without it the picture is shown at its
real size.

## Clipboard

Text copied on one computer can be pasted on the other (up to 4 MiB). Files cannot be copied. Text
copied while the clipboard was off is not handed over when you turn it on; copy it again.

## Server certificate

The first time, and whenever the certificate changes, FerroLink shows it and asks before anything
about your password is sent. Compare the fingerprint with the one your administrator gives you.
Do not accept a changed certificate you cannot explain. **Security details** shows what protects
the connection.
