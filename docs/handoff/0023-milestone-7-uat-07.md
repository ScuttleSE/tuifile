# Handoff 0023: milestone 7 and UAT 07

## Goal

Do all steps of milestone 7: the viewer, version 1. Prepare UAT 07.

The user asked for all steps in one session. Thus this handoff tells
about steps 7.1 to 7.5.

## Commits

- `be62566` core: Add the IPC protocol of the viewer
- `4a5ba53` app: Start the viewer for follow and focused mode
- `be854dc` app: Copy and paste files through the Wayland clipboard
- `a7539cc` view: Add the viewer window, IPC client and previewers
- `679840d` app: Add the menu "open with" and the association editor
- `b252fc3` xtask: Add an image and an SVG file to the demo directory
- The commit of this handoff: docs: Prepare UAT 07 and write handoff 0023

## State

- `tuifile-core/src/ipc.rs`: the messages, the socket path and the
  location chain.
- `tuifile-core/src/clipfiles.rs`: the formats of file lists in the
  clipboard.
- `tuifile-core/src/config.rs`: `write_open` writes the section
  `[open]` safely with `toml_edit`.
- `tuifile-view`: the window, the IPC client, the load in a background
  thread, text with `syntect`, images, SVG, EXIF, hex, archives and
  directories.
- `tuifile/src/view_link.rs`: the socket and the start of the viewer.
  F9 and Shift+F3 use it.
- `tuifile/src/clipboard.rs`: Ctrl+C, Ctrl+X, Ctrl+V and Alt+C.
- `tuifile`: Alt+O opens the menu "open with". The association editor
  is in the same menu.

## Open problems

- The viewer searches in the UI thread. A search in a large file stops
  the window for a short time.
- The viewer does not use the EXIF orientation.
- The focus request of Shift+F3 needs an activation token on some
  compositors. The program does not send a token.
- The clipboard does not operate on GNOME.
- The pattern that the editor suggests uses only the last extension.
- No person did the tests of the look of the viewer and of the menus.

## Next step

UAT 07. The user does the tests in `docs/uat/07-viewer.md`. Then write
the problems in the section "Changes from this UAT" and fix them. Each
fix is one commit.

## Files to read

- `docs/uat/07-viewer.md`: the tests.
- `docs/PLAN.md`: the sections "Viewer" and "File associations".
