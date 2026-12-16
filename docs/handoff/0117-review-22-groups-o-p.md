# Handoff 0117: Review groups O and P

## Goal

Fix the last issues of milestone 22 in one PR. The user asked for
groups O and P and issues 96 and 98 together on `fix/review-22-upload-3`.

## Commits

- `3c04089` upload: Keep the progress within the total of the source (issue 92)
- `9909056` sync: Count a directory that stays in remove_empty_dir as a skip (issue 93)
- `05352fc` sync: Check a remote directory again after a failed remove (issue 96)
- `bdc8a60` sync: Ask about a failed remote remove when the listing fails (issue 98)
- `45dc47c` sync: Try the remote remove when the listing gives NotFound (issue 98)
- This handoff.

## State

The read loop of `fill_part` counts only the bytes up to the scanned
size. The flat delete of `delete_dir` counts a directory that gets an
entry before the remove as a skip. Each fix has a regression test that
failed before the fix. The Opus review approved the two commits.
After a failed remote remove, the job reads the directory again. An
entry gives no error question (issue 96). On a remote VFS, a listing
that gives `NotFound` is not proof that a directory is gone. The job
tries the remove, and only its `NotFound` is proof (issue 98). Opus
approved these commits.

## Open problems

- Issue 99: vsftpd gives a question for a directory that another program removed.
- No test covers a denied listing in the tree delete. The walk asks first.
- Without `STATX_MNT_ID`, a hidden mount on the path of a sync root stops the job.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

The independent reviewer reviews the PR of groups O and P. Use the
reviewer instructions in `docs/REVIEW-22.md`. After the merge, select
the next work with the user.

## Files to read

- `docs/REVIEW-22.md`: The procedures for the review.
- `crates/tuifile-core/src/ops/upload.rs`: `fill_part` (issue 92).
- `crates/tuifile-core/src/ops/sync.rs`: `remove_empty_dir` (issues 93 and 96).
