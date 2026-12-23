# FerroLink UI guidelines

Every screen follows the conventions of the platform it runs on: macOS, Windows and Linux, with one
set of values each. All values come from
`ferrolink_ui::theme`; screens never hard-code colours, sizes or radii.

| | macOS | Windows | Linux |
|---|---|---|---|
| Font | system font (SF) | Segoe UI | built-in |
| Body text | 15 pt | 16 pt | 16 pt |
| Control height | 28 pt | 34 pt | 32 pt |
| Control / overlay radius | 6 / 10 | 4 / 8 | 6 / 8 |
| Dialog buttons, left to right | Cancel, primary | primary, Cancel | Cancel, primary |
| Shortcuts | ⌘K, ⇧⌘F | Ctrl+K | Ctrl+K |
| Settings | ⌘, ("Settings…") | Ctrl+, | Ctrl+, |

Rules for every screen:
- One primary (filled) button per view or dialog. Destructive actions use the danger style and are
  never the default button. Buttons are verb + noun, sentence case, never "OK".
- Return runs the primary action, Esc cancels or closes. Every action works with the keyboard and
  shows a visible focus ring.
- Meaning is never carried by colour alone: add an icon or a word.
- Icon-only buttons have a tooltip and the same text as accessible name.
- Section headings have more space above than below.
- Delete is undoable (toast with Undo); ask first only when it cannot be undone.
- The launcher and settings keep the platform's standard menu and shortcuts (New ⌘N/Ctrl+N, Quit,
  Close window). Only the session window passes these keys to the remote computer.

## Dialog position

Every dialog opens in the centre of its window. Questions and forms use `egui::Modal`;
information windows use `widgets::centered_window`, never `egui::Window::new` directly.

Dialogs use `widgets::dialog` (24 pt inner margin) and `widgets::dialog_title` (centred heading).
Form labels sit in one column, and the fields all start at the same place.
