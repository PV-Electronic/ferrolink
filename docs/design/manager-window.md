# Manager window (analysis, 2026-12-23)

Owner request: one in-app window on Windows, like visionapp Remote Desktop: a tree with
**Credentials** and **Connections** on the left, and tabs on the right (**Overview** and the open
sessions). Status: analysis only, nothing here is built.

## Layout

```
+ toolbar: New  Delete  Edit  | Connect  Disconnect  | Import  Search ----------------+
| Credentials              | [Overview] [srv01 x] [srv02 x]                          |
|   LAB\admin         (12) |                                                         |
|   PROD\svc           (3) |  Overview of the selected node, or the remote desktop   |
| Connections              |  of the selected session tab                            |
|   > Azure                |                                                         |
|   v Lab                  |                                                         |
|       srv01   (connected)|                                                         |
+--------------------------+ status bar ---------------------------------------------+
```

**Overview** shows, for the selected node:

| Node | Content |
|---|---|
| Credential | name, user, notes, **Used by** (click jumps to the connection), Edit, Delete |
| Folder | table of its connections: name, host, credential, state |
| Connection | settings with their source, credential, last connect, Connect |

## Owner's layout choice (2026-12-29)

This replaces the toolbar-and-top-tabs sketch above for the integrated window. Open sessions are
listed in the left panel, not in a tab strip.

```
+--------------------+---------------------------------------------------+
| CONNECTIONS      + |                                                   |
|   > Azure          |                                                   |
|   v Lab            |                                                   |
|       srv01        |   remote desktop of the selected open window      |
|       srv02        |                                                   |
|====================|                                                   |
| OPEN WINDOWS       |                                                   |
|   srv01          x |                                                   |
|   srv02          x |                                                   |
| settings   +       |                                                   |
+--------------------+---------------------------------------------------+
                     ^ drag to change the width of the left panel
```

- Left panel: the connections on top, the navigation of the open windows below, and a small row of
  actions at the bottom. Each open window has a close button; a click shows it on the right.
- The right side is the session and takes all remaining space.
- The left panel's width can be dragged and is remembered.
- Designed for full screen first.
- Visual model: a sidebar with a "Tabs" list, one highlighted row, and a bottom action row.

## What exists and what is missing

| Part | Today | Missing |
|---|---|---|
| Folder tree, search, tags, context menus | in the launcher | a two-pane layout around it |
| Connection, folder and credential forms | dialogs | showing them in the right pane |
| Shared credentials, **Used by**, move logins | Credentials window (2026-12-23) | credentials as tree nodes |
| Sessions | one process and one window each | several sessions drawn inside one window |
| Windows key, Alt+Tab to the remote side | not sent | keyboard grab (V-025) |
| Drag and drop, bulk edit | not built | V-030 |

The related plan tasks are V-030 (manager mode), S7 and V-031 (tabs) and V-025 (keyboard grab).

## The one hard decision: sessions inside the window

| Option | How | For | Against |
|---|---|---|---|
| A. One workspace process (planned, D12, V-031) | all tabbed sessions run in one process; only the visible tab draws | works on all systems, no new `unsafe` for drawing, reuses the session controller | a crash closes all tabbed sessions; the window code must be reworked to host several sessions |
| B. Embed each session process's window (Windows only) | `SetParent` puts the session window into the tab | one process per session stays | Windows only, needs `unsafe`, focus and DPI problems are common |

Recommendation: **A**, starting with the S7 spike, because it is where the risk is.

## Build order

1. **Manager layout** (no embedded sessions): tree with a **Credentials** root, **Overview** pane,
   sessions still open in their own windows and show as connected in the tree. Useful on its own.
2. **S7 spike**: two live sessions in one window, measured with large screens.
3. **Session tabs** (V-031): tab strip, switch, close, reconnect; "open in own window" stays.
4. **Keyboard grab** (V-025): Windows key and Alt+Tab while a tab has focus.
5. **Comfort**: drag and drop, multi-select, bulk edit (V-030).

## Also worth building

**Import from visionapp (`.vrd`)**: an XML file with folders, connections and credential settings.
It is not supported today. It fits the import wizard next to mRemoteNG and RDCMan.

## Open questions

1. Should the manager window replace the launcher, or be a second mode beside it?
2. When a connection is opened: in a tab by default, or in its own window?
3. Is Windows enough for the first version of tabs? macOS and Linux would follow.
