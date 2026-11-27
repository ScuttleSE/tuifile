# Handoff 0073: Secure delete

## Goal

Step 15.4: secure delete as a job. The user selects the number of
passes. The dialog shows a warning for SSDs and for copy-on-write file
systems. Add the menu choice without a key. Add tests.

## Commits

- `3012e06` ops: Add a secure delete job
- `7e4ac65` menu: Add the menu choice to wipe files
- `32d4298` docs: Describe the secure delete

## State

`tuifile_core::ops::run_secure_delete` uses the delete code in
`ops/remove.rs`. The struct `Deleter` has the field `passes`. A value
of 0 is a normal delete. Before the unlink of a regular file, the
method `wipe` writes over the contents. The last pass writes zeros. The
other passes write random data from a BLAKE3 stream with a random key
from `getrandom`. The job calls `fsync` after each pass. The progress
counts the bytes of all passes.

`OpError` has the new variants `HardLinks` and `CopyOnWrite`. The job
finds a copy-on-write file system with `fstatfs` on the open file:
btrfs, zfs, bcachefs, f2fs and nilfs2.

The menu "File" has the choice "Wipe (secure delete)…" after "Combine
files…". The hotkey letter is W. The action is `secure_delete`. It has
no key. The dialog has the field "Number of passes". The default is 3.
The range is 1 to 35. The buttons are "Cancel" and "Delete".

`docs/PLAN.md` has the section "Secure delete". The glossary has the
terms "secure delete", "pass" and "copy-on-write file system".

## Review

This review is the Opus review of the new delete code. These points
were checked:

- The job runs in the job queue, not in the UI thread.
- Links: `statat` with `SYMLINK_NOFOLLOW`, then `openat` with
  `O_NOFOLLOW`. The job compares the device and the inode of the open
  file with the entry. A change gives `SourceChanged`. Test
  `secure_delete_does_not_follow_links` (a link to a file, a link to a
  directory and a link as a top entry).
- Special files: the job does not open a device, a pipe or a socket. It
  only removes the entry. `O_NONBLOCK` is an extra guard.
- Hard links: a file with more than one link gives an error. Test
  `secure_delete_refuses_hard_links`.
- Data: the tests keep the file open, thus the inode stays after the
  unlink. They read zeros. Tests `secure_delete_writes_zeros_before_unlink`
  and `secure_delete_writes_random_data_before_the_last_pass`.
- Directories: test `secure_delete_recurses_into_directories`.
- Stop: the job checks the stop signal after each 1 MiB. The file
  stays. The next entry stays. Test `secure_delete_stop_keeps_the_file`.
- Pass count: test `secure_delete_pass_count_sets_the_bytes`.
- Errors use the error dialog. A retry sets the byte count back.

Accepted limits:

- A stop or an error in the middle of a file keeps a file with changed
  contents. This is the purpose of the job.
- A file without write permission gives an error. A normal delete can
  remove it.
- The job cannot detect an SSD. The dialog always shows the warning.
- On xfs, a file with a reflink copy shares blocks. The overwrite does
  not reach the shared blocks. The job does not detect this.
- The tests do nothing when the temporary directory is on a
  copy-on-write file system.

## Open problems

- The field of the target pattern does not select its text when it
  gets the focus (from 0071).
- In terminal mode without Wayland, a copy to the clipboard shows an
  error (from 0071).

## Next step

UAT 15: prepare the UAT of milestone 15. Read `AGENTS.md`, section
"UAT". Test the size base, the copy options, split and combine, and the
secure delete. Use `cargo xtask demo-dir`.

## Files to read

- `docs/STATUS.md`: the steps of milestone 15.
- `docs/PLAN.md`: the sections "Copy options", "Split and combine" and
  "Secure delete".
- `docs/uat/TEMPLATE.md`.
- `docs/handoff/archive/0070-size-base.md`, `0071-copy-options.md` and
  `0072-split-combine.md`.
