# Handoff 0037: Step 9.4, the multi-rename core

## Goal

Add the multi-rename to `tuifile-core`. The name patterns make the new
names. The check finds the names that are not correct. The runner
renames the entries in one directory without a loss of data. Opus
reviews the runner.

## Commits

- `dc414bd` core: Add the multi-rename name patterns
- `72188f0` ops: Add the multi-rename runner
- `68f4dbf` ops: Report entries left under a temporary rename name

## State

All checks pass. The TUI does not use the multi-rename yet.

The module `tuifile_core::rename` has this public API:

- `Options`: the name pattern, Search, Replace, Regex, `Case` and the
  counter. `Options::default()` has the pattern `[N].[E]`.
- `RenameInput`: the old name, `is_dir` and `mtime` of an entry.
- `plan(entries, parent_name, others, options)` returns
  `Result<Vec<PlannedName>, PatternError>`. `others` has the names in
  the directory that the job does not rename.
- `PlannedName`: `old`, `new` and `problem: Option<Problem>`.
- `Problem`: `Empty`, `DotName`, `InvalidChar`, `TooLong`, `Duplicate`,
  `Exists` and `NonUtf8`. Disable the button "Rename" when an entry has
  a problem.
- `PatternError` has a `Display` text for the list.
- `split_name(name)` returns the name without the extension and the
  extension.

The module `tuifile_core::ops` has the runner:

- `run_multi_rename(dir, pairs, handler, ctl)` returns
  `Result<Report, OpError>`. Each pair is `(old, new)` and each name is
  a name in `dir`. Give only the pairs where the old name and the new
  name are different. The runner ignores equal pairs.
- `Err` occurs only when the last `fsync` of `dir` fails.
- The runner uses `Handler::error` for each error. It does not use
  `Handler::conflict`. Retry, skip, skip all and stop operate as in the
  other runners.
- `Report::left` has the paths of the entries that keep a temporary
  name `.tuifile-<random>.rename`. Show each path to the user in the
  result message of the job. The other runners do not set `left`.
- `RENAME_SUFFIX` is `.rename`.

Results of the review by Opus:

- High, fixed in `68f4dbf`: a skip of the last rename of a cycle could
  leave an entry under a temporary name. The runner did not show an
  error. Now the skip uses the restore of the stop. A failed restore
  goes to `Report::left`.
- The order of the renames is correct and it stops. Each pending entry
  waits for one other entry. Thus, when no entry is ready, the entries
  have a cycle. A temporary name breaks one cycle each time.
- `RENAME_NOREPLACE` prevents each overwrite. This includes the
  duplicate names, the names of other entries and file systems that
  ignore the case of letters. An entry that waits for a skipped entry
  gets the error `Exists`.
- The runner does not follow symbolic links. The `fsync` of the
  directory one time, at the end, is correct because all renames are in
  one directory.

## Open problems

- When the last `fsync` fails, the runner returns `Err`. Then the TUI
  does not get `Report::left`. This can occur only after a restore
  failure and an `fsync` failure together.
- After a crash, an entry can keep a name `.tuifile-<random>.rename`.
  The program does not find these names at the next start.
- The runner does not check the names in the pairs. `plan` checks them.
  The TUI must give only pairs without a problem.

## Next step

Step 9.5 of milestone 9. Add Ctrl+M and the multi-rename dialog in
`tuifile`. Obey "Multi-rename" in `docs/PLAN.md`. Call `plan` for each
change of a field. Run `run_multi_rename` as a job in the job queue.
Show `Report::left` in the result. The step is complete when the
dialog works, the checks pass and a UAT document is ready if the look
changes.

## Files to read

- `docs/PLAN.md`: the section "Multi-rename".
- `crates/tuifile-core/src/rename.rs`: the names and the checks.
- `crates/tuifile-core/src/ops/multi_rename.rs`: the runner.
- `crates/tuifile/src/ops.rs`: the job queue and `run_job`.
- `docs/handoff/archive/0036-step-9-3-quick-filter.md`: the dialog
  patterns of
  step 9.3.
