# Handoff 0025: milestone 7 approved after the changes of the look

## Goal

Record the last changes of UAT 07 and the approval of the user.

## Commits

- `85105fa` view: Use the look of the TUI in the viewer
- `b21364e` app: Show images in the viewer window with F3
- The commit of this handoff: docs: Approve UAT 07 again and write handoff 0025

## State

- Milestone 7 is complete. The user approved UAT 07 and the look and
  feel after changes 6 and 7.
- The viewer uses the font of the TUI window. It has a top bar with one
  row, a function key bar and a search dialog in the layout of the TUI.
  The module `chrome.rs` of `tuifile-view` draws them.
- `ViewerColors` has the colors `border`, `dim` and `warn`.
- F3 on an image opens the viewer window when Wayland is available.
  Other files open in the terminal viewer.
- Handoff 0023 tells the state of the code after milestone 7.

## Open problems

- The viewer searches in the UI thread.
- The viewer does not use the EXIF orientation.
- The focus request of Shift+F3 does not send an activation token.
  With the Sway rule `no_focus`, the viewer can stay without focus.
- The clipboard does not operate on GNOME.
- Sway once showed a new tuifile window with a size of zero. The cause
  is not known.
- A narrow viewer window does not show the note of the top bar.
- `Message` of `ipc.rs` has an exception for the clippy rule
  `large_enum_variant`.

## Next step

Start milestone 8. Read the sections "Viewer" and "Milestones" in
`docs/PLAN.md`. Write all steps of milestone 8 in `docs/STATUS.md`.
Then do the first step.

## Files to read

- `docs/PLAN.md`: the section "Viewer".
- `docs/handoff/0023-milestone-7-uat-07.md`: the state after milestone 7.
- `crates/tuifile-view/src/load.rs`: the load of each file type.
- `crates/tuifile-view/src/chrome.rs`: the bars and the dialog.
