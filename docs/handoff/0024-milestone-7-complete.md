# Handoff 0024: the end of milestone 7

## Goal

Record the result of UAT 07.

## Commits

- `45b9daa` view: Keep all bytes of a file that is longer than the head
- `9fc5cea` window: Disable the clipboard keys of egui (the subject of the commit uses other words)
- The commit of this handoff: docs: Approve UAT 07 and complete milestone 7

## State

- Milestone 7 is complete. The user approved UAT 07.
- Handoff 0023 tells the state of the code after milestone 7.
- The section "Changes from this UAT" in `docs/uat/07-viewer.md` lists
  the fixes.

## Open problems

- The viewer searches in the UI thread.
- The viewer does not use the EXIF orientation.
- The focus request of Shift+F3 does not send an activation token.
- The clipboard does not operate on GNOME.
- Sway once showed a new tuifile window with a size of zero. The cause
  is not known.

## Next step

Start milestone 8. Read the sections "Viewer" and "Milestones" in
`docs/PLAN.md`. Write all steps of milestone 8 in `docs/STATUS.md`.
Then do the first step.

## Files to read

- `docs/PLAN.md`: the section "Viewer".
- `docs/handoff/0023-milestone-7-uat-07.md`: the state after milestone 7.
- `crates/tuifile-view/src/load.rs`: the load of each file type.
