# Handoff 0111: Review group M (issues 84 and 81)

## Goal

Fix group M of `docs/REVIEW-22.md` on `fix/review-22-upload-2`.

## Commits

- `466fa55` upload: Make the test of the Retry with a new source strict
- `db246c0` upload: Count the bytes of a file one time after a failed rename
- `3f14e76` upload: Check the last byte count in the test of a failed rename
- This handoff.

## State

Issue 84: The test `retry_uses_one_read_for_the_metadata_and_the_stamp`
requires one error, one complete file, no skip, the replacement bytes,
mode `0600`, no source and no temporary file. With `retry_once` set to
false, the test fails.

Issue 81: `upload_file` sets `bytes_done` back to its start value when
the install is not complete. The test
`failed_rename_counts_the_bytes_one_time` uses a VFS that refuses each
rename. Before the fix, the test reported 15 of 5 bytes.

The PR for group M is open. It waits for the independent review.

## Open problems

- Opus approved the changes. No test covers a conflict Skip in `install`.
- Without `STATX_MNT_ID`, a hidden mount on the path of a sync root stops the job.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

The independent reviewer reviews the PR of group M. Use the reviewer
instructions in `docs/REVIEW-22.md`. After Gitea merges group M, an
implementation agent does group N on `fix/review-22-sync-3`.

## Files to read

- `docs/REVIEW-22.md`: The procedures and the table of group N.
- `docs/handoff/0109-reviewer.md`: The reviewer handoff.
- `crates/tuifile-core/src/ops/upload.rs`: `upload_file` and the two new tests.
