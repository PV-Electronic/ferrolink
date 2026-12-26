# Documentation standard

A change is not finished until its documentation is.

## Kinds of documents

| Kind | Where | Reader |
| --- | --- | --- |
| User manual | `manual/` (`shared/`, `macos/`, `windows/`, `linux/`, `images/`) | users |
| Technical documents | `docs/`, `README.md` | developers, agents |
| Change notes | `docs/RELEASE-NOTES.md`, section `## Unreleased` | users |

The app and its documentation are English.

## A manual page

- One page per function or task, linked from [manual/README.md](../manual/README.md).
- A function page: the title, one paragraph on what it is for, `## Highlights` (three to five bullets), one section per
  part, related pages.
- Short sentences, active voice. Menus, buttons and dialogs exactly as the app shows them. Keys as `Ctrl+B`; macOS reads
  `Cmd`.
- What depends on the system goes into its folder; everything else is written once in `shared/`.
- No promises about future versions. Links are relative.

## Images and credits

The icon comes from `packaging/icons/`; `manual/images/` holds copies. Never redraw or recolour it. The manual index names
the developer team, the author, the contact and the licence.

## What to update in the same commit

| You change | Update |
| --- | --- |
| a function, menu, dialog or shortcut | its manual page, the shortcuts page, the release notes, tests |
| downloads or install steps | `docs/DOWNLOADS.md`, the system page |
| build needs | `docs/BUILDING.md`, `docs/ONBOARDING.md` |
| shared types | `docs/plan/02-contracts.md` |
