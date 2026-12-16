# Handoff 0115: Independent review after group N

## Goal

Merge group N of milestone 22. Prepare the independent review of group O.

## Commits

- `f831d5a`: Correct the skip count for a missing directory (85).
- `adb90ab` and `f74efb8`: Wait for the instance socket in a background task (86).
- `c5bb489`: Limit the wait when the socket queue is full (95).
- `fe6df2e`: Approved head of [PR 94](https://git.hemmalab.se/scuttle/tuifile/pulls/94).
- `690640f`: Gitea merged PR 94 into `main`.
- `docs: Prepare the reviewer handoff after PR #94`: This handoff.

## State

Gitea closed issues 85, 86 and 95. The merged files match the approved head.
The [first review](https://git.hemmalab.se/scuttle/tuifile/pulls/94#issuecomment-2719) found issue 95.
The [second review](https://git.hemmalab.se/scuttle/tuifile/pulls/94#issuecomment-2732) verified both queue tests.
The workspace had 1,052 passes and two ignored tests. All other checks passed.
Gitea had no open PR after the merge.

## Open problems

- Group O: [Issue 92](https://git.hemmalab.se/scuttle/tuifile/issues/92). Upload progress showed 18 of 5 bytes before Retry.
- Separate [issue 93](https://git.hemmalab.se/scuttle/tuifile/issues/93). A new child between directory checks can cause an incorrect skip count.
- UAT 18 remains open.

## Next step

Act as the independent reviewer. Another agent implements the fixes.

1. Check the open PRs and milestone 22 in Gitea. The planned branch is `fix/review-22-upload-3`.
2. If no PR is ready, report the open issues. Then stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md`. Verify the base and head before tests.
4. Ask the user before a command that needs more than one minute.
5. Ask Opus to review the move code.
6. Record each pair of `bytes_done` and `bytes_total` in `Script::progress` on the test server.
7. Increase the source from 5 to 18 bytes after the first write. Test Retry and Skip separately.
8. Check each report with a known positive total. Require `bytes_done <= bytes_total` before and after the decision.
9. Check the source change detection and the final counts. Check that Skip preserves the source.
10. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
11. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `AGENTS.md` and `docs/STATUS.md`: Project rules and current state.
- `docs/REVIEW-22.md`: Reviewer procedure, group O tests and Gitea API instructions.
- `docs/PLAN.md`: File integrity and remote transfers.
- `crates/tuifile-core/src/ops/upload.rs`: `fill_part`, progress and Retry.
- `docs/RELEASE.md`: Checks and publication after a merge.
