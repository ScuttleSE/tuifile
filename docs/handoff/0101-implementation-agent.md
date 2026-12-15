# Handoff 0101: Implementation of review groups I and J

## Goal

Prepare a new implementation agent for the last eight issues of
milestone 22.

## Commits

- `3399133` Merge of PR 65 (group H)
- `e11d38d` docs: Prepare the reviewer handoff after PR #65
- This handoff.

## State

Gitea merged groups A to H. Gitea closed issues 59, 62 and 66. Gitea has
no open PR. `docs/REVIEW-22.md` divides the eight open issues into two
groups:

- Group I, remote transfers: issues 29 and 26 on `fix/review-22-remote`.
- Group J, synchronization: issues 44, 32, 41, 31, 40 and 39 on
  `fix/review-22-sync`.

The reviewer reads `docs/handoff/0100-reviewer.md`.

## Open problems

- Groups I and J are not started.
- Issues 26, 31, 32 and 44 have no labels. Add area, priority and kind
  labels when you start the group.
- Issue 41 can need a bind mount. A bind mount needs root. Test the
  identity check with another method if root is not available.
- An old raw connection path such as `%41` is decoded. No fix is
  possible.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group I on `fix/review-22-remote`.
Create the branch from the latest `origin/main`. Fix issue 29, then
issue 26. Use "Instructions for the implementation agent" and the
group I table in `docs/REVIEW-22.md`. Write one commit and one
regression test for each issue. Confirm that each test fails before the
fix. Ask Opus to review the changes, because issue 26 changes the move
code. Update this handoff on the work branch. Open one PR. Give the
user the PR URL and stop. Answer each review with "Answer a review" in
`docs/REVIEW-22.md`. Start group J only after Gitea merges group I.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the tables of groups I and J.
- `docs/PLAN.md`: Integrity of files and remote file systems.
- `crates/tuifile-core/src/ops/upload.rs`: The upload and the removal of the source (issue 26).
- `crates/tuifile/src/app.rs`: The upload dialog and `JobSpec::Upload` (issue 29).
- The fix of issue 13 (`git log --grep '#13'`): The `Stamp` check of a local move.
