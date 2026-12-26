# Credentials

A credential is a saved sign-in that several connections can share: a name, a user name, a domain,
a password and notes. The password is kept by your system's password store, not in FerroLink's files.

## Highlights

- One sign-in for several connections, with notes.
- A folder can have a default credential.
- A new password applies to everything that uses the credential.
- Passwords are kept by your system's password store.

## Open the list

- **macOS** also: the **FerroLink** menu, then **Credentials…**.
- **All systems:** **Credentials…** in the bar at the top of the launcher.

The list shows each credential with its user, the first line of the notes and how many folders and
connections use it. It is not available in public-computer mode.

## Add a credential

1. Choose **New Credential…**.
2. Enter a **Name** (no two credentials have the same name), the **User name** and the **Password**.
   **Domain** and **Notes** are optional. `CORP\alice` and `alice@corp.example` also work in
   **User name**.
3. Choose **Save**.

## Change a password, user name or notes

Select the credential and choose **Edit…**. Leave **Password** empty to keep the stored password,
or type the new one. A stored password is never shown. Every folder and connection that uses the
credential then signs in with the new values.

## Delete a credential

Select it and choose **Delete**. FerroLink asks first and says how many folders and connections use
it. They then inherit their sign-in, and the stored password is removed. This cannot be undone.

## Assign a credential

**To a folder:** right-click the folder, choose **Edit Folder…** and set **Default credential**.
Everything in the folder uses it, unless a sub-folder or a connection says otherwise.

**To a connection:** open the connection and set **Sign-in**:

| Choice | Meaning |
|---|---|
| **Inherit** | The default credential of the folder. The entry names it. |
| A credential | This connection always uses it. |
| **Own login** | User name, domain and password for this connection only. |

If the connection has its own saved password and you choose **Inherit** or a credential, the form
says that the saved password is removed when you save.

## Which sign-in is used

1. The connection's own saved password.
2. The credential chosen on the connection.
3. The default credential of its folder, then of the folders above. A connection or folder that
   names its own user does not take a credential from further up.
4. Otherwise FerroLink asks.

With **Prompt for credentials** on, FerroLink always asks.

If a server refuses a shared credential and you then sign in with the same user name and a new
password, FerroLink asks **Update the password of the credential …?** **Update credential** changes it
for every folder and connection that uses it; **Save for this connection only** keeps the change to
this one.

## Move logins here

If many connections have their own saved login, open **Credentials…** and choose **Move Logins
Here…**. FerroLink lists which credentials it would create and which connections and folders would
use them. Nothing changes until you choose **Move**. Connections with the same user, domain and
password share one credential.

Select a credential to see **Used by**: every folder and connection that signs in with it.
