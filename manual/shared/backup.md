# Backup and restore

Choose **Backup…** in the bar at the top. The file ends in `.flbackup`.

## Back up

| Choice | In the file |
|---|---|
| Connections only | Connections, folders and default settings |
| Credentials only | Shared credentials and every saved password, encrypted |
| Connections and credentials | Both |

With credentials you type a backup password of at least 8 characters, twice. They are encrypted with
it (ChaCha20-Poly1305, key from Argon2id). **Without the password they cannot be restored.**

The connection part is not encrypted: host names and user names in it are readable. Keep the file
where only you can read it.

Not in a backup: the recent list and the settings of the application itself (theme, keyboard, log
level).

## Restore

Choose **Restore**, then **Choose File…**, and tick what you want back. Entries that already exist
stay as they are unless you tick **Replace entries that already exist**. Nothing is deleted.

A password of a single connection is restored only when that connection is on the computer, so
restore the connections first or together with the credentials.
