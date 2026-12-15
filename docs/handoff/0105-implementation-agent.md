# Handoff 0105: Implementation of review groups K and L

## Goal

Prepare a new implementation agent for the open issues of milestone 22.

## Commits

- `031866c`: Gitea merged [PR 76](https://git.hemmalab.se/scuttle/tuifile/pulls/76) (group J).
- `bf49990` docs: Prepare the reviewer handoff after PR #76
- This handoff.

## State

Groups A to J are complete. Gitea has no open PR. Milestone 22 has seven
open issues in two groups:

- Group K, follow-ups from group I: issues 71 and 67 on
  `fix/review-22-upload`.
- Group L, follow-ups from group J and a test: issues 74, 73, 72, 80 and
  75 on `fix/review-22-sync-2`.

`docs/REVIEW-22.md` gives the order and the required evidence of each
issue. The reviewer reads `docs/handoff/0104-reviewer.md`.

## Group K work

Branch `fix/review-22-upload` has these commits:

- `1a0d2f9` upload: Skip a child that disappears during the scan (#71).
- `fe2545f` upload: Let a Retry upload a changed source (#67).
- A commit that logs the skipped child (Refs #71).

Each fix has a regression test. Each test failed before its fix. The
Opus review found no defects. Issue 81 records a problem in the
progress data that the review found. The problem existed before group K.

The independent review of PR 82 found issue 83: a Retry used two reads
for the metadata and the stamp. Commit `58a582c` fixes it with one
read. A second commit applies the Opus review of that fix (Refs #83).
The Opus review found no defects.

## Open problems

- The test `instance::tests::bind_replaces_old_socket` can fail under
  load (issue 75). If a push fails on it, run the push again and record
  the failure on the issue.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group K on `fix/review-22-upload`.

1. Create the branch from the latest `origin/main`.
2. Fix the issues in the order of the group K table in `docs/REVIEW-22.md`.
3. Write one commit and one regression test for each issue. Confirm that each test fails before the fix.
4. Ask Opus to review the changes, because they change the move code.
5. Record the work in this handoff on the work branch. Open one PR.
6. Give the user the PR URL and stop.

Answer each review with "Answer a review" in `docs/REVIEW-22.md`. Start
group L only after Gitea merges group K. Use the same steps for group
L on `fix/review-22-sync-2`.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the tables of groups K and L.
- `docs/PLAN.md`: Integrity of files, remote file systems and synchronization.
- `crates/tuifile-core/src/ops/upload.rs`: The scan, `check_stamp` and the removal (group K).
- `crates/tuifile-core/src/ops/remove.rs`: `Stamp`, `Unlinked` and `remove_rel` (group K).
- `crates/tuifile-core/src/ops/sync.rs`: `check_roots`, `same_tree`, `fs_key` and `delete_dir` (group L).
- `crates/tuifile-core/src/instance.rs`: The test of issue 75 (group L).
