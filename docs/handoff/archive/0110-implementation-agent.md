# Handoff 0110: Implementation of review groups M and N

## Goal

Prepare a new implementation agent for the open issues of milestone 22.

## Commits

- `253ef41`: Gitea merged [PR 87](https://git.hemmalab.se/scuttle/tuifile/pulls/87) (group L).
- `53a2bd9` docs: Prepare the reviewer handoff after PR #87
- This handoff.

## State

Groups A to L are complete. Gitea has no open PR. Four issues remain
in two groups:

- Group M, follow-ups from group K: issues 84 and 81 on
  `fix/review-22-upload-2`.
- Group N, follow-ups from group L: issues 85 and 86 on
  `fix/review-22-sync-3`.

`docs/REVIEW-22.md` gives the order and the required evidence of each
issue. The reviewer reads `docs/handoff/0109-reviewer.md`.

## Open problems

- The test `retry_uses_one_read_for_the_metadata_and_the_stamp` is not strict (issue 84). Read the diff after each scripted edit.
- Without `STATX_MNT_ID`, a hidden mount on the path of a sync root stops the job.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group M on `fix/review-22-upload-2`.

1. Create the branch from the latest `origin/main`.
2. Fix the issues in the order of the group M table in `docs/REVIEW-22.md`.
3. Write one commit and one regression test for each issue. Confirm that each test fails before the fix.
4. Ask Opus to review the changes, because they change the move code.
5. Write a new handoff on the work branch. Open one PR.
6. Give the user the PR URL and stop.

Answer each review with "Answer a review" in `docs/REVIEW-22.md`. Start
group N only after Gitea merges group M. Use the same steps for group
N on `fix/review-22-sync-3`.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the tables of groups M and N.
- `docs/PLAN.md`: Integrity of files, remote transfers and synchronization.
- `crates/tuifile-core/src/ops/upload.rs`: `upload_file`, `install`, the test server and the test of issue 83 (group M).
- `crates/tuifile-core/src/ops/sync.rs`: `delete_dir` and `is_empty_dir` (group N).
- `crates/tuifile-core/src/instance.rs`: `Server::bind` and its tests (group N).
