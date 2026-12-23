# Status bar design (bottom bar)

Source: the status bar of the sister project notepadpv (`notepadpve/src/ui/app.rs`, `status_bar`,
`compact_status_style`, `status_message`). FerroLink's launcher uses the same pattern in
`crates/ferrolink-ui/src/launcher/status_bar.rs`. Use this for the next version and for any other
window that needs a bottom bar (session window status, v1 tabs).

## Rules

1. **One slim flat row, 28 points high.** Panel fill is the window's panel colour, no border box,
   margins left 10, right 8, top 2, bottom 2.
2. **Smaller than the rest of the window.** Body and button text in the small size (13 pt), button height 4 pt below the control height,
   button padding 7 x 2.
3. **Information on the left, actions on the right.** Lay out the right side first with a
   right-to-left layout, then let the information take the room that is left.
4. **Shortcut hints sit beside their button** (`kbd_hint`), written the way the platform writes
   them (Cmd on macOS).
5. **Narrow windows drop things in this order:** information text first (below 520 pt), then the
   shortcut hints (below 380 pt). Buttons stay. notepadpv instead moves its zoom control to its own
   row below 820 pt; use that when a control must never be dropped.
6. **Messages** (notepadpv): a short note (up to 40 characters, not an error) is plain text after a
   separator. A long note or any error shows as a small "Error" or "Info" indicator button that
   opens a details window. The status bar never shows a long error text.

## What FerroLink's launcher shows

Left: "3 connections · 1 favorite" (muted). Right (Windows and Linux): "About". New Connection…,
Credentials… and Settings… are in the top action bar (`launcher/action_bar.rs`).

## Not done yet (next version)

- The message area (rule 6) is not in the launcher; the launcher still uses toasts for Undo and
  failures. Moving short notes into the bar would follow notepadpv.
- The session window has no status bar; the toolbar and badges are in the overlay.
