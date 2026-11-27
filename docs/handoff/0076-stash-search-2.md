# Handoff 0076: Stash and search, part 2

## Goal

Milestone 18: the stash and the search, part 2. Then prepare UAT 23.

## Commits

- `71ef54a` docs: Design the stash and the search, part 2
- `3d43e14` find: Add filters, a depth limit, hex and a VFS walk
- `2e801ff` vfs: Support results in all VFS types and the stash
- `6d24bcb` find: Add the new fields, other VFS types and templates
- `e90e2b9` stash: Add the stash actions, the stash tab and the menu
- xtask: Add search test data to demo-dir
- docs: Add UAT 23 and handoff 0076 for milestone 18

## State

`tuifile-core/src/find.rs` has the filters for the size, the age and
the permissions, the depth limit, hexadecimal bytes and files without
the text. `find::run_vfs` walks an archive or a server.

`SearchVfs` keeps a base location. A join of a result gives the real
location in the VFS of the base. The stash is a `SearchVfs` with a list
of real locations. When one entry of the stash is not local, the stash
is read-only.

`tuifile/src/app/find_dialog.rs` has the find dialog, the search and
the templates. `tuifile/src/app/stash.rs` has the stash actions. The
state file keeps the templates in `find_templates`.

`cargo xtask demo-dir` makes the directory `search2` for UAT 23.

## Open problems

- The stash is only in memory. Question Q1 of UAT 23 asks the user.
- A move or a rename does not change the stash. The old entry does not
  show after the next read.
- The age filter has no absolute date. Question Q2 asks the user.
- A text search on a server reads each file through the network.
- Nobody did a manual check of the dialog and the stash tab before
  the UAT.
- No change touched the job queue or the copy code. Thus no Opus review
  occurred.

## Next step

UAT 23: the user tests milestone 18 with `docs/uat/23-stash-search-2.md`.
Write each problem as a task in the UAT document and fix it. The user
must also answer the questions Q1 to Q3. When the user approves, start
milestone 19.

## Files to read

- `docs/uat/23-stash-search-2.md`: the tests and the questions.
- `docs/PLAN.md`: the sections "Search" and "Stash".
- `crates/tuifile/src/app/find_dialog.rs` and
  `crates/tuifile/src/app/stash.rs`.
