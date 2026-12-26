# Connections

## Highlights

- **Quick connect:** opens a server by name, without saving anything first.
- Saved connections in folders, with favorites and a recent list.
- Each row shows its state and opens the remote desktop or a command line.
- A deleted connection comes back with **Undo**.

## The bar at the top

**New Connection…**, **Credentials…** and **Settings…** are at the top of the launcher. In
public-computer mode there is no **Credentials…**.

## Connect quickly

Type a host name, or `host:port`, in the **Quick connect:** field and press Enter. **Ctrl+K** puts the
cursor there. FerroLink asks for your user name and password when the server needs them.
Press **Esc** to clear the field.

If the server offers only old encryption, see [Servers with old security](server-without-tls.md).

## Save a connection

1. Choose **New Connection…** in the bar at the top (**Ctrl+N**).
2. Enter the host (the full name, for example `server01.example.com`) and a name.
3. Change other settings only where you need to. A value you leave alone comes from the folder or
   from the defaults. The less common settings are under **Advanced**.
4. Choose a **Folder** if the connection belongs in one. **No folder** is the top level.
5. Enter **Tags** if you want them, separated by commas (see [Folders and tags](folders-and-tags.md)).
6. Choose **Save**, or **Save and connect**.

To bring in many connections from another program, see [Import connections](import.md).

FerroLink tells you when the host name cannot be found.

If you changed the form and press **Esc** or click outside it, FerroLink asks **Discard your
changes?** with **Keep editing** and **Discard changes**. A form you did not change closes at once.
**Cancel** always closes the form at once.

## Keyboard layout

**Keyboard layout** under **Advanced** sets the keyboard layout the remote computer uses.

- **Follow system** uses the language and region of your computer. That is not always the keyboard
  you use. If keys give the wrong characters, choose a layout from the list, for example
  **German (Germany, Austria)**, **French (France)** or **Swiss German**.
- If the defaults set a layout, one connection can choose another layout, but not **Follow system**.
- The row is not shown when you edit an `.rdp` file, because that file format has no place for a
  layout.

## Your connections

The launcher has these lists:

- **Favorites** shows the connections you marked with the star. The list appears only when at least
  one connection is a favorite.
- **Recent** shows the connections you tried last, newest first.
- **All connections** shows every saved connection, favorites included, in a tree of folders. Folders
  come first at each level, then the connections, each sorted by name. If you have no connection yet,
  it says **Add or import a connection to see it here.** The line of the list has the buttons
  **New Folder…** and **Import…**. See [Folders and tags](folders-and-tags.md) and
  [Import connections](import.md).

The dot in front of a row shows its state: green connected, red error, gray not connected.

Each server has at most one open window. If you connect to a server that is already open, FerroLink
shows **This server is already open**. On a Mac the existing window also comes to the front.

Right-click a saved connection to see its menu:

- **Connect**, **Connect as Admin**, **Edit…**
- **More**, with **Duplicate**, **Copy Hostname**, **Move to Folder…** and **Forget Saved Password**
- **Delete**

Right-click a folder to see its menu: **Add New Connection…**, **New Folder…**, **Edit Folder…**,
and **Delete Folder** or **Delete Folder…**. See [Folders and tags](folders-and-tags.md).

**Duplicate** makes a copy named with **(copy)** after the name.

The trash icon in a **Recent** row, and **Remove from recent** in its menu, only remove the entry
from the Recent list. They do not delete the saved connection. **Clear recent** empties the list.

To work with a saved connection, select it, then use **Ctrl+E** to edit it, **Ctrl+D** to change
its favorite mark and **Delete** to remove it. On a Mac, see [macOS](../macos/README.md).

## Delete and Undo

A deleted connection is removed at once. The message **Deleted** and the connection name appears,
with **Undo**, for about 6 seconds. **Undo** brings the connection back with its saved password.

A deleted folder works the same way, with the message **Deleted folder** and the folder name. Its
contents come back with it. See [Folders and tags](folders-and-tags.md#delete-a-folder).

## Defaults

**Settings** (**Ctrl+,**) holds the values every connection uses unless it sets its own.

## Passwords

A saved password is kept by your system's password store, not in FerroLink's files. While FerroLink
runs, it asks for a password only once per connection.

- After a successful sign-in with a typed password, the session window asks **Save credentials for**
  the server name, with **Save**, **Not now** and **Never for this host**. Choose **Never for this
  host** if FerroLink should not ask again for that server.
- To remove the saved password of one connection, right-click it, choose **More**, then **Forget
  Saved Password**. The connection stays. The next connect asks for the password again. A password
  that several connections share through a [credential](credentials.md) is not removed.
- Deleting a connection also removes its saved passwords. This happens when the **Undo** message
  goes away (about 6 seconds), or when FerroLink closes, whichever comes first.

FerroLink shows **Saved password removed** when the password is gone. If it cannot remove the
password, it shows **Could not delete the saved password**.

## Screen and console icons

Each connection row has two icons: the **screen** opens the remote desktop (as a click on the name
does), the **console** opens a command line in your [SSH terminal](ssh-terminal.md).
