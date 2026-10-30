# Handoff 0006: File operations

## Goal

Do steps 2.2 to 2.7 of milestone 2. Prepare UAT 02.

## Commits

- `bbd7255` ops: Add the copy, move and delete runners
- `736614c` ops: Fix integrity problems from the review
- `5b32b1c` ops: Add the move to the freedesktop.org trash
- `96e1d35` ops: Add the job queue
- `74760a0` ops: Fix job queue and trash problems from the review
- `c57966e` dialog: Add the dialogs, the job questions and the progress
- `2b156c6` ops: Check that the target directory exists
- `097880c` app: Add copy, move, rename, make directory, trash and delete
- `1392784` app: Add pattern marks and the directory watcher
- `1234131` xtask: Add test data for the file operations
- `0c48e91` ui: Wrap long lines in dialogs
- `b55cb2c` app: Expand ~ in the target path of copy and move

## State

- `tuifile-core::ops` has the runners: `run_transfer`, `run_delete` and
  `move_to_trash`. They block. A `Handler` gets the progress and gives
  the decisions after errors and conflicts.
- The copy writes a temporary file, copies the metadata, calls `fsync`,
  checks the size and renames the file. It uses a reflink, then
  `copy_file_range`, then a normal copy. The delete uses directory
  handles with `O_NOFOLLOW`.
- `tuifile::ops::JobQueue` runs one job at a time in a blocking task.
  Questions go to the event loop through a oneshot channel.
- `tuifile::dialog` has one dialog type for all dialogs. `ui::draw_dialog`
  draws it. A separate keymap gives the dialog actions.
- `tuifile::watch` runs a thread with a `notify` watcher for the
  directories of the panels.
- Two reviews by Opus found problems. The commits `736614c` and
  `74760a0` fix them. The open problems below are the rest.
- The benchmarks are not slower than at the end of milestone 1.

## Open problems

- A move that merges a directory asks the conflict question again in
  the copy. It also replaces the metadata of the existing directory.
- A crash leaves `.tuifile-*.part` files. No code removes them.
- The trash finds the top directory of a mount from device numbers.
  On a bind mount, the move can fail with an error. No data is lost.
- Space does not calculate the size of a directory.
- The pattern marks and the watcher are in one commit, `1392784`.
- The open problems of handoff 0004 stay.

## Next step

Do UAT 02 with the user. The user does the tests in
`docs/uat/02-file-operations.md`. Write each problem as a task in the
section "Changes from this UAT". Fix each problem in its own commit.

## Files to read

- `AGENTS.md`: the section "UAT".
- `docs/uat/02-file-operations.md`: the tests and the results.
- `crates/tuifile/src/app.rs`: the actions, the dialogs and the jobs.
- `crates/tuifile/src/ui.rs`: the drawing of the dialogs.
