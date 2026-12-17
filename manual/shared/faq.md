# Frequently asked questions

**Can I open `.rdp` files?**
Yes, by double-click or from the command line. Settings in a file can never weaken security.

**Can I start FerroLink like mstsc?**
Yes: `ferrolink /v:server01 /f`, `/w:1600 /h:900`, `/admin`, `/public`, `/prompt`.
`ferrolink --help` lists all options.

**What does `/public` do?**
Nothing is saved: no passwords, no recent entry, no log file.

**What is not supported yet?**
Remote Desktop gateways, multiple monitors, sound, drive and printer redirection, file copy.

**Can I keep my connections on a USB stick?**
Yes, with a portable copy. See the page for your system, or start with `--config <folder>`.

**Does FerroLink send anything to the maker?**
No. It contacts GitHub only when you press **Check for updates**.
