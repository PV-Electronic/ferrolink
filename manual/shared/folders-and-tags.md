# Folders and tags

Use folders to group connections, for example one folder per customer or per site. Use tags to
mark connections across folders, for example `web` or `production`.

## Highlights

- Folders form a tree and can be nested up to 32 levels.
- A folder can hold settings and a default credential for everything in it.
- Tags mark connections across folders; search them with `tag:name`.
- Deleting a folder with contents asks first.

## Where the folders are

The **All connections** list shows the folders and connections as a tree.

- Click a folder name, or press **Enter** or **Space** on it, to open or close the folder.
- The number at the right of a folder is the count of connections below it, including the
  connections in its sub-folders. Point at the number to see the words.
- Press **Tab** to move from row to row. The list scrolls with the focus.
- A connection with no folder is at the top level of the list.

## Create a folder

1. Choose **New Folder…** on the **All connections** line. This makes a folder at the top level.
2. To make a folder inside another folder, right-click that folder and choose **New Folder…**.
3. Enter a **Name**. The name must not be empty and must not contain `/`.
4. Choose a **Parent folder**, or leave it at **No folder** for the top level.
5. Choose **Save**.

Folders can be nested up to 32 levels deep.

If you changed the form and press **Esc** or click outside it, FerroLink asks **Discard your
changes?** with **Keep editing** and **Discard changes**. **Cancel** closes the form at once.

## Edit a folder

1. Right-click the folder and choose **Edit Folder…**.
2. Change the name or the parent folder, or the settings (see below).
3. Choose **Save**.

The parent folder list does not offer the folder itself or one of its sub-folders.

## Create a connection in a folder

Press the **+** button (**Add New Connection**) at the end of the folder's line, or right-click the
folder and choose **Add New Connection…**. The form opens with the folder already
chosen. You can also choose the folder in the **Folder** field of the form.

## Move a connection to another folder

1. Right-click the connection, choose **More**, then **Move to Folder…**.
2. In the list, choose the folder. **No folder** is the top level. Each folder is shown with its
   full path, for example `Customers/Web`.
3. Choose **Move**. Choose **Cancel** to keep the connection where it is.

You can also choose the folder in the **Folder** field of the connection form.

## Delete a folder

There are two cases.

**An empty folder** is deleted at once. Right-click it and choose **Delete Folder**. The message
**Deleted folder** and the name appear, with **Undo**.

**A folder with contents** asks first. Right-click it and choose **Delete Folder…**. FerroLink
shows the question **Delete the folder “name”?** and says what the folder contains, for example
**It contains 3 connections and 1 folder.**

- **Keep contents** deletes the folder. Its connections and sub-folders move one level up, to the
  folder that held the deleted folder (or to the top level).
- **Delete everything** deletes the folder and everything in it.
- **Cancel** keeps everything. **Esc** and **Enter** also cancel.

After either choice, the message **Deleted folder** appears with **Undo**.

### Undo

**Undo** brings back the folder and everything that was removed or moved with it, in one step. The
message stays for about 6 seconds. Connections that were deleted with the folder keep their saved
passwords until the message goes away, as with a deleted connection (see
[Connections](connections.md)). If the folder's parent was also deleted, the folder comes back at
the top level.

Only the last deletions can be undone. FerroLink keeps the last 10 deletions for Undo.

## Settings for a folder

A folder can hold settings for everything in it. Open the folder with **Edit Folder…** and expand
**Settings for everything in this folder**. The fields are the same as in a connection: port,
user name, domain, admin session, display, colour depth, remote scale, smart sizing, clipboard,
prompt for credentials and keyboard layout. **Advanced** holds the less common ones.

A folder never holds a password itself. It can name a **Default credential** (see
[Credentials](credentials.md)). A folder also never turns on **Allow old, insecure RDP security**.
That switch belongs to one connection only.

### Which setting wins

FerroLink uses the first value it finds in this order:

1. The setting of the **connection** itself.
2. The **profile** of the connection, if it has one.
3. For each folder above the connection, from the nearest folder up to the top level: the setting
   of the folder.
4. The **defaults** (**Settings**, **Ctrl+,**).

A field that a connection or folder does not set takes the value from the next level. The form
says where the value comes from under each field, for example **inherited from the parent folder**,
**folder or Default** or **Default**.

Example: the defaults use port 3389. The folder **Web** sets port 3390. A connection in **Web**
does not set a port. It uses 3390. If the connection sets port 4000, it uses 4000.

### Reset a field

When a connection or folder sets its own value, the field shows the link **reset** under it. Click
**reset** to remove the own value. The field then takes the value from the next level again.

Profiles are part of the resolution order, but this version has no screen to choose a profile.

## Tags

Tags are short words that you add to a connection. A connection can have any number of tags.

1. Open the connection form and enter the tags in **Tags**, separated by commas, for example
   `web, production`.
2. Under the field, FerroLink offers up to five existing tags that match the word you are typing.
   Click one to add it.

Tags are not case sensitive. `Web` and `web` are the same tag. The first spelling you use is kept.
Empty tags and repeated tags are removed.

### Search by tag

Type `tag:` followed by the tag name in the quick connect field at the top of the launcher.

- `tag:web` lists the connections with a tag that starts with `web`.
- `tag:` alone lists every connection that has any tag.
- If no connection has the tag, the list says **No connection has this tag.**

A tag query never offers **Connect to**. Other searches also find connections by their tags. Those
matches are listed after the matches by name.

Searching by tag only finds connections. It does not start a connection from the command line.
