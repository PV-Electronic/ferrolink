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
| Saved credentials were rejected | The saved password is no longer valid. Type the password again. To remove the old one, use **Forget Saved Password** in the launcher |
| This server is already open | FerroLink keeps one window for each server. Use that window. On a Mac it is brought to the front |
| Could not save the password. You will be asked again next time. | The password store did not keep the password. Check that it works, then connect again |
| Could not remember your choice for this server. | The choice was not saved. Check that the config folder can be written, then try again |
| Could not delete the saved password | The password store did not remove the password. Check it, then try again |
| The keys give the wrong characters | Choose the layout of your keyboard under **Keyboard layout** (in the connection, under **Advanced**). Do not use **Follow system** |

## The password is asked again

FerroLink asks again when:

- you chose **Not now** or **Never for this host** in the **Save credentials** question, so the
  password was not kept;
- you used **Forget Saved Password** for the connection;
- **Prompt for credentials** is on for the connection or in **Settings**;
- the session was started with `/public`, which saves nothing;
- the password store did not keep the password (see the messages above).

## Folders and tags

| Message | What to do |
|---|---|
| the folder name must not be empty | Type a name |
| the folder name must not contain '/' | Remove the `/`. A name is one level, so use a second folder for the next level |
| the parent folder does not exist | Choose another parent folder, or **No folder** |
| a folder cannot be moved into one of its own subfolders | Choose a folder that is not inside the one you move |
| the parent folder is part of a loop in the folder tree | Choose another parent folder. Such a loop is not allowed in the file |
| folders can be nested at most 32 levels deep | Move the folder to a higher level |
| No connection has this tag. | Check the spelling after `tag:`. Tags are not case sensitive |

## Import

Messages about import files, and what to do, are on the [Import connections](import.md) page.
Passwords that could not be saved during an import are listed there too.

## Log files

One file per program run, kept for 7 days. Where it is depends on your system: see the page for
[Windows](../windows/README.md), [macOS](../macos/README.md) or [Linux](../linux/README.md).
Passwords are never written to a log. Logs do contain host names; check before you send one.
