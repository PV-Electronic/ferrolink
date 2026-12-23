# Frequently asked questions

**Can I open `.rdp` files?**
Yes, by double-click or from the command line. Settings in a file can never weaken security.

**Can I import my connections from mRemoteNG or Remote Desktop Connection Manager?**
Yes. Choose **Import…** on the **All connections** line. Passwords are only imported if you tick the box.
See [Import connections](import.md).

**Are my passwords saved in a folder?**
No. A folder never holds a password. It can name a default credential, whose password is in your
system's password store (see [Credentials](credentials.md)). Folders can also hold other settings.
See [Folders and tags](folders-and-tags.md).

**Does a folder turn on old, insecure RDP security?**
No. That switch works on one connection only.

**Can I start FerroLink like mstsc?**
Yes: `ferrolink /v:server01 /f`, `/w:1600 /h:900`, `/admin`, `/public`, `/prompt`.
`ferrolink --help` lists all options.

**What does `/public` do?**
Nothing is saved: no passwords, no recent entry, no log file.

**What is not supported yet?**
Remote Desktop gateways (gateway settings are kept, but FerroLink does not use them yet), multiple monitors, sound, drive and printer redirection, file copy, bulk edit of connections, and drag and drop in the connection list.

**Can I keep my connections on a USB stick?**
Yes, with a portable copy. See the page for your system, or start with `--config <folder>`.

**Does FerroLink send anything to the maker?**
No. It contacts GitHub only when you press **Check for updates**.
