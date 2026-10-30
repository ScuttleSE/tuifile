# Handoff 0020: the end of milestone 5

## Goal

Record the result of UAT 05. Add the request for a UI for the file
associations to the plan.

## Commits

- The commit of this handoff: docs: Approve UAT 05 and complete milestone 5

## State

- Milestone 5 is complete. The user approved UAT 05 with no problems.
- The user asks for a better UI for the file associations. With it, the
  user can easily change the associations of the system. `docs/PLAN.md`
  puts the association editor in milestone 7, with the menu "open with".

## Open problems

- A click on the tab bar does nothing.
- The labels of the function key bar do not follow keymap changes.
- The hotlist keeps only local paths.

## Next step

Start milestone 6. Read the sections "Archives" and "Milestones" in
`docs/PLAN.md`. Write all steps of milestone 6 in `docs/STATUS.md`.
Then do the first step.

## Files to read

- `docs/PLAN.md`: the sections "Archives", "Integrity of files" and
  "File associations".
- `crates/tuifile-core/src/vfs/`: the VFS trait and the local VFS.
