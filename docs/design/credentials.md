# Credential management (1.0)

Owner request (2026-12-23): show, add, assign, annotate and update login credentials, including
stored passwords. A folder can have a default credential; a connection inherits it or has its own.

## Model

A **credential** is a `Profile` (`ferrolink-core`, model): `name`, `settings.username`,
`settings.domain` and the new field `notes`. Its password is stored only in the system keychain,
under `SecretKey::Profile(id)`, together with user name and domain. `connections.toml` never holds a
password. The schema version stays 1: `notes` has a serde default.

`Connection::profile` assigns a credential to a connection, `Folder::profile` sets the default
credential of a folder. Screen texts say "credential", never "profile".

## Which login a connection uses

The first that applies:

1. The connection's own saved password (`SecretKey::Connection`).
2. The credential assigned to the connection.
3. Nothing is inherited when the connection names its own user (`settings.username`): the sign-in
   prompt appears, filled with that user.
4. The folders, nearest first: a folder's default credential. A folder that names its own user and
   has no default credential stops the walk. At most 32 levels, cycles stop the walk.
5. None: the sign-in prompt appears.

"Always prompt" and public-computer mode use no stored login at all, as before.

`Store::login_for(&Connection) -> Option<ProfileId>` returns the credential of steps 2 to 4.

## Store

- `Store::delete_profile(id)` removes the credential and unassigns it from every connection and
  folder, in one write. It does not touch the keychain; the caller deletes the secret.
- `Store::profile_usage(id)` returns the number of folders and connections that name it directly.

## Screens

**Credentials window** (launcher: status bar on Windows and Linux, FerroLink menu on macOS; hidden in
public-computer mode). A list with name, `DOMAIN\user`, the first line of the notes and how often it
is used. Buttons: New Credential…, Edit…, Delete.

**Credential form**: Name (required, unique without regard to case), User name (required), Domain,
Password, Notes (several lines). A new credential needs a password. When editing, an empty password
field keeps the stored password; a saved password is never shown. Password text is wiped from the
field's undo history. Keychain calls never run on the UI thread. If the keychain write fails, the
form stays open and says why, and no half-made credential remains.

**Delete** asks first, names how many folders and connections use it, and has Cancel as default.

**Folder form**: "Default credential": Inherit, or one of the credentials.

**Connection form**: "Sign-in": Inherit (naming what would be used), one of the credentials, or
Own login (user name, domain, password). Choosing Inherit or a credential removes the connection's
own saved password on Save, and the form says so before. The form shows Own login when the
connection has its own saved password or user name.

**Refused shared credential** (session window): when the refused attempt used a credential and the
following typed sign-in succeeds with the same user name and domain, the save bar offers **Update
credential** (writes `SecretKey::Profile`), **Save for this connection only**, Not now, Never for this
host. A different user never updates a shared credential.

## Move Logins Here (2026-12-23)

The window lists under **Used by** every folder and connection that signs in with the selected
credential, inherited ones included. **Move Logins Here…** shows a preview and then:

1. Groups the logins of connections (own saved password, or own user name without a credential) and
   of folders (own user name without a default credential) by user, domain and password, without
   regard to case in user and domain. An existing credential with the same three is reused.
2. A login without a password is left alone when the same user has a password somewhere: a server is
   never given a password it did not have.
3. Writes the new shared passwords, then the store in one write, then removes the old own passwords.
   If a step fails, earlier data stays.
