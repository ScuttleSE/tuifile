# Handoff 0043: milestone 9 complete

## Goal

Record the approval of UAT 09. Milestone 9 is complete.

## Commits

- `6d0d1a8` docs: Write handoff 0042 and the tests of change 1
- The commit of this handoff: docs: Approve UAT 09 and write handoff 0043

## State

- The user approved UAT 09 and the tests R1 to R11 of change 1. The
  look and feel is OK.
- Alt+F7 opens the find dialog. The results show in a result tab in
  the inactive panel. The search VFS is in
  `crates/tuifile-core/src/vfs/search.rs`.
- Ctrl+S opens the quick filter. Ctrl+M opens the multi-rename dialog.
  Shift+F2 compares the directories. Alt+Q shows the preview panel.
- Handoffs 0039 to 0042 tell the details of steps 9.6 and 9.7, the UAT
  and change 1.

## Open problems

- The watcher of a result tab sees only changes in the start directory.
  Ctrl+R reads the results again.
- A rename during a running search can show a result two times.
- The function key bar does not change its labels in the new dialogs.
- Only the mouse wheel scrolls the preview panel.
- With a quick filter, the marked count in the status bar includes the
  entries that do not show.
- After a crash, a `.tuifile-*.rename` file can stay. No data is lost.
- Ctrl+M arrives as Enter in a terminal without the kitty keyboard
  protocol.

## Next step

Start milestone 10. Read the section "Milestones" in `docs/PLAN.md`.
Milestone 10 adds SFTP, then FTP. Write the design in `docs/PLAN.md`.
Write all steps of milestone 10 in `docs/STATUS.md`. Then do the first
step.

## Files to read

- `docs/PLAN.md`: the sections "Milestones", "Rules of the design" and
  "Integrity of files".
- `docs/STATUS.md`: the steps of the previous milestones.
- `crates/tuifile-core/src/vfs/mod.rs`: the VFS trait.
- `docs/handoff/0042-uat-09-result-tab.md`: the search VFS, an example
  of a VFS that is not an archive.
