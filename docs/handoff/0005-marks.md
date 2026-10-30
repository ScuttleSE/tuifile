# Handoff 0005: Marks

## Goal

Plan the steps of milestone 2. Do step 2.1: marks.

## Commits

- `b7d0a6c` panel: Add marks with Insert, Space, * and Ctrl+A

## State

- `docs/STATUS.md` has the steps of milestone 2.
- `Tab` keeps one mark flag for each entry in `marks`. The tab keeps
  the count and the size of the marked entries in `marked_stats`.
- Insert and Space set or remove the mark and move the cursor down.
  The key `*` inverts the marks. Ctrl+A marks all visible entries.
- `Tab::target_entries` gives the marked entries. When no entry has a
  mark, it gives the cursor entry. The file operations must use it.
- A sort and a refresh keep the marks. A change of directory removes
  them. When the user hides the hidden entries, their marks are removed.
- The status bar shows "Marked: N dirs, N files, size" in the marked
  color.

## Open problems

- Space does not calculate the size of a directory yet.
- The open problems of handoff 0004 stay.

## Next step

Do step 2.2 of milestone 2: the copy engine in `tuifile-core`.

- Copy one file or one directory tree from a local location to a local
  location.
- Obey rules 1 to 9 of "Integrity of files" in `docs/PLAN.md`.
- Give progress data through a callback or a channel. Let the caller
  stop the copy.
- Write a test for each rule, for example a stop in the middle of a
  copy and a file without read permission.
- Ask the Opus model to review the change.

## Files to read

- `docs/PLAN.md`: the sections "Integrity of files" and "Speed and
  response".
- `crates/tuifile-core/src/vfs/mod.rs`: the VFS trait.
- `crates/tuifile-core/src/vfs/local.rs`: the local VFS.
- `crates/tuifile-core/src/location.rs`: the location type.
