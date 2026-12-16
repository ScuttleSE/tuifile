# Handoff 0113: Implementation of review groups N and O

## Goal

Prepare a new implementation agent for the open issues of milestone 22.

## Commits

- `0c42e8d`: Gitea merged [PR 91](https://git.hemmalab.se/scuttle/tuifile/pulls/91) (group M).
- `da961d2` docs: Prepare the reviewer handoff after PR #91
- This handoff.

## State

Groups A to M are complete. Gitea has no open PR. Three issues remain
in two groups:

- Group N, follow-ups from group L: issues 85 and 86 on
  `fix/review-22-sync-3`.
- Group O, a follow-up from group M: issue 92 on
  `fix/review-22-upload-3`.

`docs/REVIEW-22.md` gives the order and the required evidence of each
issue. The reviewer reads `docs/handoff/0112-reviewer.md`.

## Open problems

- Issue 92: The progress can show more bytes than the total when the source grows during a read.
- Without `STATX_MNT_ID`, a hidden mount on the path of a sync root stops the job.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group N on `fix/review-22-sync-3`.

1. Read the open issues and PRs in Gitea. Skip work that another PR covers.
2. Create the branch from the latest `origin/main`.
3. Fix the issues in the order of the group N table in `docs/REVIEW-22.md`.
4. Write one commit and one regression test for each issue. Confirm that each test fails before the fix.
5. Ask Opus to review the changes to the sync job.
6. Write a new handoff on the work branch. Open one PR.
7. Give the user the PR URL and stop.

Answer each review with "Answer a review" in `docs/REVIEW-22.md`. Start
group O only after Gitea merges group N. Use the same steps for group
O on `fix/review-22-upload-3`.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the tables of groups N and O.
- `docs/PLAN.md`: Integrity of files, synchronization and single-instance mode.
- `crates/tuifile-core/src/ops/sync.rs`: `delete_dir` and `is_empty_dir` (issue 85).
- `crates/tuifile-core/src/instance.rs`: `Server::bind` and its tests (issue 86).
- `crates/tuifile-core/src/ops/upload.rs`: `fill_part`, `refresh` and the progress (issue 92).
