# Handoff 0103: Implementation of review groups J and K

## Goal

Prepare a new implementation agent for the last open issues of
milestone 22.

## Commits

- `c934475`: Gitea merged [PR 68](https://git.hemmalab.se/scuttle/tuifile/pulls/68) (group I).
- `5396433` docs: Prepare the reviewer handoff after PR #68
- This handoff.

## State

Groups A to I are complete. Gitea has no open PR. Milestone 22 has eight
open issues in two groups:

- Group J, synchronization: issues 44, 32, 41, 31, 40 and 39 on
  `fix/review-22-sync`.
- Group K, follow-ups from group I: issues 71 and 67 on
  `fix/review-22-upload`. The Opus reviews of group I found them.

`docs/REVIEW-22.md` gives the order and the required evidence of each
issue. The reviewer reads `docs/handoff/0102-reviewer.md`.

## Open problems

- Issues 31, 32 and 44 have no labels. Add area, priority and kind
  labels when you start group J.
- Issue 41 can need a bind mount. A bind mount needs root. Test the
  identity check with another method if root is not available.
- A stamp does not detect an overwrite with the same size in one clock
  tick. No fix is possible.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group J on `fix/review-22-sync`.

1. Create the branch from the latest `origin/main`.
2. Fix the issues in the order of the group J table in `docs/REVIEW-22.md`.
3. Write one commit and one regression test for each issue. Confirm that each test fails before the fix.
4. Ask Opus to review the changes, because they change the sync job.
5. Record the work in this handoff on the work branch. Open one PR.
6. Give the user the PR URL and stop.

Answer each review with "Answer a review" in `docs/REVIEW-22.md`. Start
group K only after Gitea merges group J. Use the same steps for group
K on `fix/review-22-upload`.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the tables of groups J and K.
- `docs/PLAN.md`: Integrity of files, remote file systems and synchronization.
- `crates/tuifile-core/src/sync.rs` and `crates/tuifile-core/src/ops/sync.rs`: The sync plan and the sync job (group J).
- `crates/tuifile-core/src/ops/upload.rs`: The scan, `check_stamp` and the removal (group K).
- `crates/tuifile-core/src/ops/remove.rs`: `Stamp`, `Unlinked` and `remove_rel` (group K).
