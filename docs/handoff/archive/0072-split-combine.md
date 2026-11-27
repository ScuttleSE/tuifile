# Handoff 0072: Split and combine

## Goal

Step 15.3: split and combine files as jobs, with a checksum file. Add
the menu choices. Add integrity tests.

## Commits

- `dc7960a` ops: Add split and combine jobs with a checksum file
- `18dca22` menu: Add the menu choices to split and combine files
- `0f3baa3` docs: Describe split and combine

## State

The module `tuifile_core::ops::split` has `run_split`, `run_combine`,
`parse_size`, `part_name`, `checksum_name`, `checksum_for` and
`Checksums`. The parts have the names `name.001`, `name.002` and so on.
The checksum file is `name.blake3`. It has the format of `b3sum`. The
first line is the full file. The other lines are the parts.

`OpError` has the new variants `TooManyParts`, `ChecksumFile`,
`MissingPart`, `ChecksumMismatch` and `SourceChanged`.

The menu "File" has the choices "Split file…" and "Combine files…".
They have no keys. The actions are `split` and `combine`. The split
dialog has the fields "Target directory" and "Part size". The default
part size is `100M`. The combine dialog has the field "Target
directory". The default target directory is the inactive panel, when it
is local. The jobs use the job queue, the progress dialog and the
conflict dialog.

`docs/PLAN.md` has the section "Split and combine". The glossary has the
terms "part" and "checksum file".

## Review

This review is the Opus review of the new copy code. These points were
checked:

- Temporary file, `fsync` and rename: each part, the checksum file and
  the combined file use `create_temp`, `sync_all`, `install` and
  `sync_dir`. The tests check that no temporary file stays.
- A stop in the middle: a split installs no part before all parts and
  the checksum file are complete. Tests
  `stop_in_split_leaves_no_files_and_the_source` and
  `stop_in_combine_leaves_no_target`.
- Checksum mismatch: the combine compares the hashes before the rename.
  Tests `bad_part_gives_an_error_and_no_target` and
  `bad_full_hash_gives_an_error_and_no_target`.
- Missing part: test `missing_part_gives_an_error`.
- Source untouched: the jobs open the sources only for read. The tests
  compare the source after the job.
- Conflicts: the job asks before the first write. Skip changes nothing.
  Stop keeps the old target. Tests `split_conflict_*` and
  `combine_conflict_stop_keeps_the_old_target`.
- A checksum file with a name that is a part, or with `/`, gives an
  error. Test `combine_cannot_write_onto_a_part`.
- A source that changes during the split gives `SourceChanged`.

Accepted limits:

- A failure during the renames of a split can keep some parts without
  the checksum file. When the split replaces an old checksum file, the
  combine finds the bad parts by their hashes. No data is lost.
- A combine needs the checksum file. Parts from Double Commander with a
  `.crc` file cannot be combined.
- Old parts with higher numbers stay after a split with fewer parts. The
  combine uses only the parts in the checksum file.

## Open problems

- The checksum of the parts is not checked again after the split. The
  hash comes from the data that the job read.
- The field of the target pattern does not select its text when it
  gets the focus (from 0071).
- In terminal mode without Wayland, a copy to the clipboard shows an
  error (from 0071).

## Next step

Step 15.4: secure delete as a job. Add the number of passes. Show a
warning for SSDs and for copy-on-write file systems. Add the menu
choice without a key. Add tests. The step is complete when all checks
pass and the handoff is written.

## Files to read

- `docs/BACKLOG.md`: the section "Secure delete".
- `docs/PLAN.md`: the sections "Integrity of files" and "Split and
  combine".
- `docs/STATUS.md`: the steps of milestone 15.
- `crates/tuifile-core/src/ops/split.rs`: a recent example of a job.
