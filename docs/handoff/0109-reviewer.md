# Handoff 0109: Independent review after group L

## Goal

Merge group L of milestone 22. Prepare the independent review of group M.

## Commits

- `cbc009a`: First review of [PR 87](https://git.hemmalab.se/scuttle/tuifile/pulls/87).
- `b2d2339`: Use the visible mount ID after a move (issue 88).
- `e9b01df` and `cc07595`: Refuse an old mount table (issue 89).
- `437a088`: Test the check without mount IDs (issue 90).
- `4a5d521`: Approved head of PR 87.
- `253ef41`: Gitea merged PR 87 into `main`.
- `docs: Prepare the reviewer handoff after PR #87`: This handoff.

## State

Groups A through L are complete. Gitea closed issues 74, 73, 72, 80, 75, 88, 89 and 90.
The merged files match the approved head. Gitea and the local clone no longer have the group L branch.
The [third review](https://git.hemmalab.se/scuttle/tuifile/pulls/87#issuecomment-2659) confirmed that the sync job preserved the archive with and without mount IDs.
The workspace had 1,046 passes and two ignored tests. Ten runs of the core library tests passed.

## Open problems

Gitea had no open PR at this handoff. [Milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22) has four open issues.

- Group M: The Retry test can pass without an upload (84). A failed rename counts bytes twice (81).
- Separate issues: A flat delete counts a missing directory as a skip (85). A closed socket can appear active (86).
- UAT 18 remains open.

## Next step

Act as the independent reviewer. Another agent implements the fixes.

1. Check the open PRs and milestone 22 in Gitea. The planned branch for group M is `fix/review-22-upload-2`.
2. If no PR is ready, report the open issues. Then stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md`. Check the base and head before tests.
4. Ask the user before a command that needs more than one minute.
5. Use the test server with disposable data. Check that the test for issue 84 fails when Retry skips the upload.
6. Require one error and a complete move. Check the replacement bytes, mode `0600` and removal of the source.
7. For issue 81, force a rename error. Test Retry and Skip. Check that `bytes_done` never exceeds `bytes_total`.
8. Ask Opus to review changes to the move code.
9. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
10. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `AGENTS.md` and `docs/STATUS.md`: Project rules and current state.
- `docs/REVIEW-22.md`: Reviewer procedure, group M tests and Gitea API instructions.
- `docs/PLAN.md`: Integrity of files and remote transfers.
- `crates/tuifile-core/src/ops/upload.rs`: Upload, Retry, progress and the test server.
- `docs/RELEASE.md`: Checks and publication after a merge.
