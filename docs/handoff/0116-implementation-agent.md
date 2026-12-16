# Handoff 0116: Implementation of review groups O and P

## Goal

Prepare a new implementation agent for the open issues of milestone 22.

## Commits

- `690640f`: Gitea merged [PR 94](https://git.hemmalab.se/scuttle/tuifile/pulls/94) (group N).
- `8cabc60` docs: Prepare the reviewer handoff after PR #94
- This handoff.

## State

Groups A to N are complete. Gitea has no open PR. Two issues remain in
two groups:

- Group O, a follow-up from group M: issue 92 on
  `fix/review-22-upload-3`.
- Group P, a follow-up from group N: issue 93 on
  `fix/review-22-sync-4`.

`docs/REVIEW-22.md` gives the order and the required evidence of each
issue. The reviewer reads `docs/handoff/0115-reviewer.md`.

## Open problems

- Issue 92: The progress can show more bytes than the total when the source grows during a read.
- Issue 93: `remove_empty_dir` does not count a directory that stays as a skip.
- Without `STATX_MNT_ID`, a hidden mount on the path of a sync root stops the job.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group O on `fix/review-22-upload-3`.

1. Read the open issues and PRs in Gitea. Skip work that another PR covers.
2. Create the branch from the latest `origin/main`.
3. Fix the issues in the order of the group O table in `docs/REVIEW-22.md`.
4. Write one commit and one regression test for each issue. Confirm that each test fails before the fix.
5. Ask Opus to review the changes to the move code.
6. Write a new handoff on the work branch. Open one PR.
7. Give the user the PR URL and stop.

Answer each review with "Answer a review" in `docs/REVIEW-22.md`. Start
group P only after Gitea merges group O. Use the same steps for group
P on `fix/review-22-sync-4`. Ask Opus to review the changes to the
sync job.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the tables of groups O and P.
- `docs/PLAN.md`: Integrity of files, synchronization and remote transfers.
- `crates/tuifile-core/src/ops/upload.rs`: `fill_part`, `refresh` and the progress (issue 92).
- `crates/tuifile-core/src/ops/sync.rs`: `delete_dir` and `remove_empty_dir` (issue 93).
