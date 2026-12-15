# Handoff 0102: Independent review after group I

## Goal

Merge group I of milestone 22. Prepare the independent review of group J.

## Commits

- `e1819bd`: Keep local sources when the stamp is missing (issue 70).
- `2f696c6` and `a311d58`: Move hard links across source trees and test an external edit (issue 69).
- `98960c9`: Approved head of [PR 68](https://git.hemmalab.se/scuttle/tuifile/pulls/68).
- `c934475`: Gitea merged PR 68 into `main`.
- `docs: Prepare the reviewer handoff after PR #68`: This handoff.

## State

Groups A through I are complete. Gitea closed issues 26, 29, 69 and 70.
The merged files match the approved head. Gitea and the local clone no longer have the group I branch.
The [second review](https://git.hemmalab.se/scuttle/tuifile/pulls/68#issuecomment-2396) confirmed both fixes from the first review.
The workspace had 1,027 passes and one ignored test. Three additional tests passed.

## Open problems

Gitea had no open PR at this handoff. [Milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22) has six open issues in group J:

- 44: Checks of synchronization roots. 32: Remote paths with `..`. 41: Overlap through a bind mount.
- 31: Deletes below a directory without a preview. 40: Repeated questions after Skip. 39: Hidden directory deletes.

Issues 67 (Retry after a source change) and 71 (a child disappears during the scan) remain open outside milestone 22.
UAT 18 is pending.

## Next step

Act as the independent reviewer. Another agent implements the fixes.

1. Check the open PRs and milestone 22 in Gitea. The planned branch for group J is `fix/review-22-sync`.
2. If no PR is ready, report the remaining issues. Then stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md` for one PR at a time.
4. Check the base and head before tests. Use disposable directories for the group J tests.
5. Check the preview and the files after the job. Ask Opus to review each synchronization change.
6. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
7. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `AGENTS.md` and `docs/STATUS.md`: Project rules and current state.
- `docs/REVIEW-22.md`: Reviewer procedure, group J tests and Gitea API instructions.
- `docs/PLAN.md`: Integrity of files, remote file systems and synchronization.
- `docs/RELEASE.md`: Checks and publication after a merge.
