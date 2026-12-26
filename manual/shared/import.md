# Import connections

FerroLink can read connections from three sources:

- an **mRemoteNG** file, `confCons.xml`;
- a **Remote Desktop Connection Manager** file, `.rdg`;
- one or more **.rdp** files.

The import reads the file. It never changes the file. Keep your original file until you have checked
the result.

To see the imported folders and tags afterwards, read [Folders and tags](folders-and-tags.md).
Connections in general are on the [Connections](connections.md) page.

## Highlights

- Reads mRemoteNG, Remote Desktop Connection Manager (`.rdg`) and `.rdp` files.
- Shows a preview before anything is written.
- Saves passwords only when you tick the box.
- Never changes the file you import.

## Start the import

1. On the **All connections** line, choose **Import…**. While the passwords of an earlier import are
   still being saved, **Import…** is greyed out. Its tooltip says **The passwords of the last import
   are still being saved.**
2. Choose the source: **mRemoteNG (confCons.xml)**, **Remote Desktop Connection Manager (.rdg)** or
   **.rdp files**. The line under each choice says what it reads.
3. Choose **Choose file…**, or **Choose files…** for .rdp files. Pick the file in the dialog of your
   system.
4. FerroLink reads the file. Then it shows the **preview**: the number of connections and folders,
   and the tree.
5. Check the preview. Read the notes under it. Change the options (see below).
6. Choose **Import N connections**. The **Import into** field is set to **No folder** by default.
7. The result shows what was written. Choose **Done**.

Choose **Back** to go to the previous step. Choose **Cancel** at any time before the import is
written. Nothing is written when you cancel.

## Import from mRemoteNG

1. In mRemoteNG, open the connections file (**confCons.xml**) that you want to import.
2. Save the file in mRemoteNG with the encryption **AES** and the block cipher mode **GCM**.
   FerroLink cannot read other encryption settings.
3. In FerroLink, start the import and choose **mRemoteNG (confCons.xml)**.
4. Choose **Choose file…** and pick the file.
5. If FerroLink asks **This file is protected with a password.**, type the master password of the
   file in **Password** and choose **Open**. See [Master password](#master-password).

## Import from Remote Desktop Connection Manager

1. In Remote Desktop Connection Manager, save the file with **File**, then **Save**. The file has the
   extension `.rdg`.
2. In FerroLink, start the import and choose **Remote Desktop Connection Manager (.rdg)**.
3. Choose **Choose file…** and pick the `.rdg` file.

### Sign-in data

FerroLink turns each credentials profile of the file that is in use into a
[credential](credentials.md), and links the connections and folders that used it. A credential that
you already have with the same name, user name and domain is used again, and keeps its password.

**Passwords (Windows only).** Passwords saved in Remote Desktop Connection Manager are protected by
Windows. FerroLink on Windows can read them when you are signed in with the **same Windows account**
that saved the file, on the same computer or one that shares that account's protection. Tick **Save
the N passwords from the file** to keep them in Credential Manager. A group with its own user name and
password becomes a credential named after the folder, set as the folder's default.

FerroLink cannot read passwords that the file protects with a certificate or another Windows account,
and it never imports gateway passwords. On macOS and Linux no password is read: after the import,
open **Credentials…** and enter the password of each credential once.

## Import .rdp files

1. In FerroLink, start the import and choose **.rdp files**.
2. Choose **Choose files…** and select one or more `.rdp` files. Hold **Ctrl** (Windows) or **Cmd**
   (Mac) to select several.
3. Each file becomes one connection. The connection takes its name from the file name without the
   extension. If two files have the same name, the second is named `name (2)`.

## Master password

Only mRemoteNG can have a master password.

- If you did not set a master password in mRemoteNG, FerroLink opens the file without asking.
- If you set a master password, FerroLink asks for it. Type it in **Password** and choose **Open**.
- If the password is wrong, the message **This password does not open the file.** appears. Type it
  again, or choose **Back**.

FerroLink does not store the master password.

## What is taken over

### mRemoteNG

| Item | Taken over | Note |
|---|---|---|
| Folders | Yes | A `/` in a name becomes `-`. An empty name becomes `Folder`. |
| Name and host | Yes | An empty name is replaced by the host. |
| Host with port, `host:port` | Yes | The port becomes the connection's port. |
| Port | Yes | Not taken if the value is inherited from the folder. |
| User name and domain | Yes | Not taken if the value is inherited from the folder. |
| Password | Only when you tick the box | See [Passwords](#passwords). |
| Admin session (console session) | Yes | |
| Resolution: fit to window, full screen, smart size, fixed size | Yes | |
| Colours: 16 and 32 bit | Yes | 256 colours become 16 bit. A note says so. |
| Clipboard | Yes | Files from mRemoteNG before 2.7 share the clipboard. |
| Favorite | Yes | |
| RD Gateway | Kept, not used yet | The form shows **Gateway** as **Configured**, greyed out with **Not available yet**. |
| Inherited fields (`Inherit…` set) | Left empty | The value comes from the folder. |
| SSH, VNC and other protocols | No | Skipped. A note gives the count. |
| Connections without a host | No | Skipped. A note gives the count. |
| Passwords protected by Windows (DPAPI) | No | See [Never imported](#never-imported). |
| Passwords from an external credential provider | No | The connection is imported without a password. |

### Remote Desktop Connection Manager

| Item | Taken over | Note |
|---|---|---|
| Groups and the file | Yes, as folders | A group without a name is named `Folder`. |
| Server name | Yes | Host. A port after `:` becomes the port. An invalid port is ignored. |
| Display name | Yes | Becomes the name. |
| Port | Yes | |
| User name and domain | Yes | From the logon settings, or from the credential profile named in the file. |
| Credential profiles in use | Yes, as credentials | Linked to their connections and folders. |
| Credential profile not in the file | No user name | A note gives the count. |
| Password | Windows only, when you tick the box | See [Sign-in data](#sign-in-data). A note counts those not taken. |
| Admin session (console session) | Yes | |
| Remote desktop size: full screen, same as client area, fixed size | Yes | |
| Colour depth 15 or 16 bit, 24 or 32 bit | Yes | Other values are left empty. |
| RD Gateway | Kept, not used yet | A note says **N gateway settings were kept, but FerroLink does not use RD Gateway yet.** Only settings that are used by a folder or connection itself are counted. |
| Servers without a host name | No | Skipped. A note gives the count. |
| Groups nested deeper than 32 levels | Not created | Their servers go to the deepest folder. A note says so. |
| Inherited settings (`FromParent`) | Left empty | The value comes from the folder. |

### .rdp files

| Item | Taken over | Note |
|---|---|---|
| Full address, host and port | Yes | If the file has no port, the server port is used. |
| User name and domain | Yes | `DOMAIN\user` is split into domain and user name. |
| Admin session | Yes | |
| Screen size, full screen, smart sizing, dynamic resolution | Yes | |
| Colour depth (`session bpp`) | Yes | Other values become 32 bit, with a note. |
| Clipboard, prompt for credentials | Yes | |
| Scale factor | Yes | Only 100 to 200 percent. Other values are ignored, with a note. |
| RD Gateway | Kept, not used yet | A note says **RD Gateway settings are kept, but FerroLink does not use them yet.** |
| Password | No | A note says it was not imported. |
| Server authentication or NLA off | The setting is not taken | FerroLink always uses NLA and checks the certificate. A note says so. |

## Never imported

- Passwords protected by Windows (DPAPI) in mRemoteNG and .rdp files, and on macOS and Linux also
  those in Remote Desktop Connection Manager files.
- Gateway passwords.
- Passwords from an external password service or credential provider.
- The old, insecure RDP security setting. An import never turns on **Allow old, insecure RDP
  security**. Turn it on for a connection yourself, if you need it.
- Certificates and certificate pins. An import never trusts a certificate for you.
- Remote Desktop Connection Manager's own lists: Smart groups, Favorites and Recent.

## Passwords

- Passwords are imported only when you tick **Save the N passwords from the file**. This box
  appears only when the file has passwords. It is not ticked by default.
- The passwords are stored in the password store of your computer: Keychain on a Mac, Credential
  Manager on Windows, and the Secret Service on Linux. The muted line under the box says so.
- A connection that already had a password keeps it. The import does not overwrite it.
- Only the passwords of new connections are saved.
- After the import, the result shows **N passwords saved.** If a password cannot be saved, it says
  **N passwords could not be saved. FerroLink will ask for them when you connect.**

## Skip existing connections

The box **Skip connections that already exist** is ticked by default. A connection counts as existing
when the store already has it, with the same name and host and the same port. It also counts as
existing when it has the same ID.

- With the box ticked, existing connections are left out. The result says how many were skipped.
- With the box cleared, every connection is imported again as a new connection.

Folders with the same name in the same place are merged with the existing folder. A folder is
written only if at least one of its connections is written, or if the source folder is empty.

## Importing the same file twice

With **Skip connections that already exist** ticked, a second import of the same file writes
nothing. The result says **Imported 0 connections. N already existed and were skipped.** (singular: **1 already existed and was skipped.**)

With the box cleared, the connections are added a second time.

## Messages and what to do

| Message | What to do |
|---|---|
| **This file is protected with a password.** | Type the master password of the mRemoteNG file and choose **Open**. |
| **This password does not open the file.** | Type the master password again. |
| **This file has no Remote Desktop connections.** | Check that you chose the right file. Nothing can be imported from it. |
| **Cannot read <path>: <reason>.** | Check that the file exists and that your user can read it. |
| **The file is larger than 64 MB.** | FerroLink does not read files that large. |
| **The file is not valid XML.** / **The file is not UTF-8 text.** | Check that the file is the one you saved. Do not edit it by hand. |
| **The file is not an mRemoteNG connections file.** / **The file is not a Remote Desktop Connection Manager file.** | Choose the source that matches the file. |
| **This file uses the old encryption format (CBC), which FerroLink cannot read. In mRemoteNG choose AES and GCM and save the file again.** | Open the file in mRemoteNG, choose **AES** and **GCM**, save, and import again. |
| **This file uses the … mode / engine, which FerroLink cannot read.** (other ciphers or modes) | The same fix: in mRemoteNG choose **AES** and **GCM** and save again. |
| **This file is protected with Windows (DPAPI) and its content is encrypted, which FerroLink cannot read.** | FerroLink cannot read this file as it is saved. In mRemoteNG, save it again with AES and GCM and a master password, then import again. |
| **This file was saved by an older version of Remote Desktop Connection Manager. Open it in version 2.7 or later, save it, and import it again.** | Open the file in Remote Desktop Connection Manager 2.7 or later, save it, and import again. |
| **This file uses a newer Remote Desktop Connection Manager file format, which this version of FerroLink does not support yet.** | Save the file in an older version, or wait for a newer FerroLink. |
| **This file was written by a newer mRemoteNG version. Please check the imported connections.** | The file is read, but check the result carefully. |
| **This file asks for too much key derivation work (iterations times passwords is above 1,000,000,000).** | FerroLink refuses the file for safety. Save the file again in mRemoteNG, or import fewer connections with passwords. |
| **No .rdp files were selected.** | Choose at least one file. |
| **None of the .rdp files could be read.** | Check the files. Open one of them in Remote Desktop Connection Manager or another client to check it. |
| **N files could not be read and were skipped: names.** (singular: **1 file could not be read and was skipped: name.**) | The other files were imported. Check the named files. |
| **The file could not be read: no thread is available.** | Close other programs and try again. |
| **The store refused the import: <reason>.** | The connections were not written. Check that the config folder can be written and that the disk has space, then try again. |
| **N SSH, VNC or other connections were skipped. FerroLink opens only Remote Desktop.** (singular: **1 SSH, VNC or other connection was skipped.**) | FerroLink opens only Remote Desktop connections. |
| **N connections without a host were skipped.** (RDCMan: **N servers without a host name were skipped.**) | Add the host in the source program, if you need the connection. |
| **N entries use a credentials profile that is not in the file; no user name was taken from it.** | Add the user name to the connection in FerroLink. |
| **N passwords were not imported, because Windows protects them for one user account.** (macOS, Linux) | Enter the password of each credential under **Credentials…**, or when you connect. |
| **N passwords could not be read, because the file protects them with a certificate or another Windows user account.** (Windows) | Sign in to Windows with the account that saved the file and import there, or enter the passwords again. |
| **N gateway or unused passwords were not imported.** (Windows) | Nothing to do: FerroLink does not use them. |
| **N passwords could not be saved. FerroLink will ask for them when you connect.** | Connect and type the password. |
| **N gateway settings were kept, but FerroLink does not use RD Gateway yet.** (singular: **1 gateway setting was kept, but FerroLink does not use RD Gateway yet.**) (.rdp: **RD Gateway settings are kept, but FerroLink does not use them yet.**) | The gateway is kept but not used yet. Connect without the gateway. |

The notes under the preview are the warnings of the import. Notes are open when there are three or
fewer. Choose a note's heading to show or hide the list.
