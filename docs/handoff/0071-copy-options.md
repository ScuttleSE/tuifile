# Handoff 0071: The copy options

## Goal

Step 15.2: add the copy options to the dialogs of F5 and F6. The
options are a target pattern, the metadata to keep and the copy of the
entry that a link points to.

## Commits

- `151345f` ops: Add copy options to the transfer runner
- `e5e9c83` dialog: Add the copy options to the F5 and F6 dialogs
- `e3c733c` docs: Describe the copy options

## State

The module `tuifile_core::ops::mask` has the target pattern
(`NameMask`). The syntax is the syntax of Double Commander. `*` is the
original part. `?` is one character. The last `.` divides the pattern
into a name part and an extension part.

`Options` has the field `copy: CopyOptions`. `CopyOptions` has `keep`
(owner, permissions, times), `follow_links` and `mask`. The default
gives the old behavior. `copy_file`, `copy_symlink` and `finish_dir`
get a `Keep` value. Without the permissions, a new file gets the mode
`0666` without the bits of the umask. The function reads the umask
from `/proc/self/status`.

`check_targets` runs before the first write. A target that is a
different source stops the job. Two sources of a move with one target
stop the job. In a copy, the second target gives a conflict. The
pattern changes only the names of the selected entries. A copy that
follows links makes a plan step `Loop` for a link to a directory that
contains the link. The step gives the error `LinkLoop`. A move never
follows links.

The F5 and F6 dialogs for local directories are forms. A new field
type, the checkbox, uses one row. Space or a click changes it. A
letter key in a checkbox pushes the button with this hotkey. The paste
of files and the drop of files use the same dialog. The dialogs for
archives and servers do not have the options.

`docs/PLAN.md` has the section "Copy options". The glossary has the
terms "target pattern", "copy options" and "checkbox".

## Review

This review is the Opus review of the change to the copy and the move
code. These points were checked:

- Temporary file, `fsync` and rename: a target with a new name uses the
  same `copy_file` and `install`. The tests check that no temporary
  file stays.
- No removal of a source before the copy is complete: the removal uses
  the source path, not the target path. The test
  `mask_move_renames_and_removes_the_source` checks the rename path and
  the copy path.
- Conflicts with new names: the conflict question gets the new target
  path. A skip keeps the source of a move. An overwrite uses a
  temporary file. Test
  `conflict_with_a_renamed_target_asks_and_keeps_the_old_file`.
- A pattern can map a source onto a different source. `check_targets`
  stops such a job before the first write. Tests
  `mask_that_targets_a_different_source_is_refused` and
  `mask_that_gives_one_name_for_two_sources_is_refused`.
- A link loop in a copy that follows links: the walk keeps the
  directories that are open and does not enter one again. Test
  `follow_links_copies_the_target_of_each_link`.
- A move with the option for links: the runner ignores the option.
  Test `move_never_follows_links`.

Accepted limits:

- `finish_dir` now reads the metadata with `stat`, not `lstat`, so that
  a followed link to a directory gives the metadata of the directory.
  When another program replaces a source directory with a link during
  a copy, the target directory can get the metadata of the link
  target. Only the metadata changes. No data is lost.
- A followed link to a directory gives the extended attributes of the
  link, not of the directory. Most links have none.
- A copy that follows links can contain the target directory, through
  a link. The plan is complete before the first write, thus the copy
  ends.

## Open problems

- The field of the target pattern does not select its text when it
  gets the focus. The user must delete `*.*` first.
- A move in one file system uses `rename`. Thus it keeps all metadata
  when the checkboxes are off. A move to a different file system obeys
  the checkboxes.
- The multi-rename counter fields do not get a cursor on a click.
- In terminal mode without Wayland, a copy to the clipboard shows an
  error.

## Next step

Step 15.3: split and combine as jobs, with a checksum file. Add the
menu choices. Add integrity tests. Ask the Opus model to review the
change. The step is complete when all checks pass and the handoff is
written.

## Files to read

- `docs/BACKLOG.md`: the content of milestone 15.
- `docs/PLAN.md`: the sections "Integrity of files" and "Copy options".
- `docs/STATUS.md`: the steps of milestone 15.
