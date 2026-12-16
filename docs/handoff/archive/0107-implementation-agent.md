# Handoff 0107: Implementation of review groups L and M

## Goal

Prepare a new implementation agent for the open issues of milestone 22.

## Commits

- `a7069e4`: Gitea merged [PR 82](https://git.hemmalab.se/scuttle/tuifile/pulls/82) (group K).
- `d134efd` docs: Prepare the reviewer handoff after PR #82
- This handoff.

## State

Groups A to K are complete. Gitea has no open PR. Seven issues remain
in two groups:

- Group L, follow-ups from group J and a test: issues 74, 73, 72, 80 and
  75 on `fix/review-22-sync-2`.
- Group M, follow-ups from group K: issues 84 and 81 on
  `fix/review-22-upload-2`.

`docs/REVIEW-22.md` gives the order and the required evidence of each
issue. The reviewer reads `docs/handoff/0106-reviewer.md`.

## Open problems

- The test `retry_uses_one_read_for_the_metadata_and_the_stamp` is not
  strict (issue 84). An edit of the test did not apply, but the commit
  message of the review fix tells that it did. Read the diff after each
  scripted edit.
- The test `instance::tests::bind_replaces_old_socket` can fail under
  load (issue 75). If a push fails on it, run the push again and record
  the failure on the issue.
- A local sync stops when `/proc/self/mountinfo` is not available.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group L on `fix/review-22-sync-2`.

1. Create the branch from the latest `origin/main`.
2. Fix the issues in the order of the group L table in `docs/REVIEW-22.md`.
3. Write one commit and one regression test for each issue. Confirm that each test fails before the fix.
4. Ask Opus to review the changes, because they change the sync job.
5. Write a new handoff on the work branch. Open one PR.
6. Give the user the PR URL and stop.

Answer each review with "Answer a review" in `docs/REVIEW-22.md`. Start
group M only after Gitea merges group L. Use the same steps for group
M on `fix/review-22-upload-2`.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the tables of groups L and M.
- `docs/PLAN.md`: Integrity of files, remote file systems and synchronization.
- `crates/tuifile-core/src/ops/sync.rs`: `check_roots`, `same_tree`, `fs_key`, `delete_dir` and the bind mount test (group L).
- `crates/tuifile-core/src/instance.rs`: The test of issue 75 (group L).
- `crates/tuifile-core/src/ops/upload.rs`: `upload_file`, `install` and the test of issue 83 (group M).
