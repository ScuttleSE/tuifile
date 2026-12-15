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

The reviewer reads `docs/handoff/archive/0100-reviewer.md`.

## Group I on `fix/review-22-remote`

| Issue | Commit | Change | Test |
|---|---|---|---|
| 29 | `3967622` | The upload dialog keeps the spaces of the destination. | `upload_keeps_the_spaces_of_the_destination` |
| 26 | `9bd5fe2` | The upload takes a `Stamp` of each local source. It checks the stamp before the install and before the removal. | `upload_move_keeps_a_source_appended_after_its_copy` |
| 26 | `4fa34a4` | The removal records the unlinked hard links, from the Opus review. | `upload_move_removes_two_hard_links_of_one_file` |

Review round 1 on PR 68 (head `f932bd9`) gave issues 70 and 69:

| Issue | Commit | Change | Test |
|---|---|---|---|
| 70 | `e1819bd` | The scan reads the identity and the stamp with one call. A failed read is an error. The removal refuses a local file without a stamp. | `upload_move_keeps_a_local_file_without_a_stamp` |
| 69 | `2f696c6` | The check before the install accepts a stamp that only the unlinks of the job changed. | `upload_move_of_two_selected_hard_links` |
| 69 | `a311d58` | Opus review: the test edit starts when the first link is gone. | `upload_move_of_two_selected_hard_links` |

Opus approved round 1. Issue 71 tells a follow-up: a child that
disappears during the scan stops its source tree.

The first Opus review found one more problem. Issue 67 tells it: a Retry
after a changed source always fails. The copy mode also refuses a
source that changed during the upload. This is intentional.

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
