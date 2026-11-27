# Handoff 0077: lsd style, file colors and viewer, part 3

## Goal

Milestone 19: the lsd style, the file colors and the viewer, part 3.
Then prepare UAT 24.

## Commits

- `8ec40fe` docs: Design the lsd style, file colors and viewer, part 3
- `e8e65e2` core: Add the owner of an entry and name lookup
- `1d3fcb0` theme: Add the column colors of the lsd style
- `6928d28` config: Add the panel style, file groups and column text
- `79a23ee` git: Add the Git status of the entries of a directory
- `69ab73e` view: Add encoding menu, line numbers, rotation and file moves
- `0a714ce` panel: Add file colors to the names
- `f0626d3` panel: Add the lsd style
- `1dac4a3` panel: Add the Git status column
- docs: Add UAT 24 and handoff 0077 for milestone 19

## State

`tuifile-core` has the modules `owner`, `filegroup`, `columns` and
`git`. `git` uses the crate `gix`. The config has `[panel]` and
`[[file_group]]`. A theme has `[column_colors]`.

`crates/tuifile/src/lsd.rs` gives the column layout of the lsd style.
`crates/tuifile/src/ui.rs` draws it. The Git status job runs after each
read of a local directory, when the column `git` is visible.

`tuifile-view` has the encoding menu (`e`, F8), the line numbers (`l`),
the rotation (`r`, Shift+`r`) and the next file (`]`, `[`, Alt+Right,
Alt+Left). The modules are `encodings.rs` and `neighbor.rs`.

## Open problems

- Nobody did a manual check of the lsd style and the viewer before the
  UAT.
- The first frame can read `/etc/passwd` in the UI thread one time,
  when the background read of the owners is not complete.
- The owner names do not change after the first read.
- The column widths are fixed.
- The Git status of a large repository can be slow. Nobody measured it.
- The Git conflict status has no test.
- The questions Q1 to Q4 in UAT 24.

## Next step

The user approved UAT 24. Milestone 19 is complete. Start milestone 20:
write its steps in `docs/STATUS.md`. Read "Single-instance mode and
command line options" in `docs/BACKLOG.md`.

## Files to read

- `docs/uat/24-lsd-style-viewer-3.md`: the tests and the questions.
- `docs/PLAN.md`: the sections "File colors", "Panel style" and "Keys
  of the viewer, part 3".
