# Handoff 0022: the end of milestone 6

## Goal

Record the result of UAT 06.

## Commits

- The commit of this handoff: docs: Approve UAT 06 and complete milestone 6

## State

- Milestone 6 is complete. The user approved UAT 06 with no notes.
- Handoff 0021 tells the state of the code after milestone 6.

## Open problems

- The `unrar` parser has no test with real output.
- When an extracted directory goes into a directory that exists, the
  transfer runner copies its content again.
- The extract runner does not keep the modification time of
  directories. 7z archives do not keep links, modes and times.
- The program reads a tar member from the start of the archive.
- The program reads an archive again each time that the user opens it.
- The labels of the function key bar do not show Alt+F5.
- A click on the tab bar does nothing.
- The hotlist keeps only local paths.

## Next step

Start milestone 7. Read the sections "Viewer", "File associations"
and "Milestones" in `docs/PLAN.md`. Write all steps of milestone 7 in
`docs/STATUS.md`. Then do the first step.

## Files to read

- `docs/PLAN.md`: the sections "Viewer" and "File associations".
- `docs/handoff/0021-milestone-6-uat-06.md`: the state after milestone 6.
- `crates/tuifile-view/`: the viewer crate.
- `crates/tuifile-core/src/vfs/`: the VFS that the viewer uses.
