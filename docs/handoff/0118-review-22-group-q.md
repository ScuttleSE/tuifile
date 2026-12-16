# Handoff 0118: Review group Q

## Goal

Fix the last open issues of milestone 22 in one PR. Gitea merged
groups O and P in [PR 97](https://git.hemmalab.se/scuttle/tuifile/pulls/97).
Group Q has issues 100, 101 and 99 on `fix/review-22-upload-3`.

## Commits

- `4b8fe63` sync: Check a remote directory again before each remove try (issue 100)
- `f443d7a` ftp: Do not find "not found" in the path of a reply (issue 101)
- `6052381` sync: Ask about an ambiguous vsftpd remove reply (issue 99)
- `1f8adba` ftp: Remove only the full path from a reply before the check (Opus review, issue 101)
- This handoff.

## State

The flat delete of a directory compares the metadata with the
approved state before each remove try. A replacement during an error
question gets the changed-entry question (issue 100). The FTP error
mapping removes the full path from a reply before it searches for
"not found". A reply about a denial never gives `NotFound` (issue 101).
The ambiguous 550 reply of vsftpd keeps the error question. After
Retry, the job finds no directory and asks nothing more (issue 99).
Each issue has a regression test that failed before its fix. The test
of issue 99 runs without end on the code before the fix of issue 100.
Opus approved the first three commits. The fourth commit applies its
finding 1 in a simpler form.

## Open problems

- Issue 102: The tree delete does not check a replaced empty subdirectory.
- Without `STATX_MNT_ID`, a hidden mount on the path of a sync root stops the job.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

The independent reviewer reviews the PR of group Q. Use the reviewer
instructions in `docs/REVIEW-22.md`. After the merge, select the next
work with the user.

## Files to read

- `docs/REVIEW-22.md`: The procedures for the review and the table of group Q.
- `crates/tuifile-core/src/ops/sync.rs`: `delete_dir` and `remove_empty_dir` (issues 99 and 100).
- `crates/tuifile-core/src/remote/ftp.rs`: `map_error` and `says_missing` (issue 101).
