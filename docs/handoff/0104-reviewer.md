# Handoff 0104: Independent review after group J

## Goal

Merge group J of milestone 22. Prepare the independent review of group K.

## Commits

- `11226a8` and `f05f25e`: Keep mount path bytes in the overlap check and test the check (issue 77).
- `e7c7a0a`: Count a directory with a filtered child as a skip (issue 78).
- `eef00ae`: Read only the first level when the preview has no children (issue 79).
- `223379b`: Approved head of [PR 76](https://git.hemmalab.se/scuttle/tuifile/pulls/76).
- `031866c`: Gitea merged PR 76 into `main`.
- `docs: Prepare the reviewer handoff after PR #76`: This handoff.

## State

Groups A through J are complete. Gitea closed issues 44, 32, 41, 31, 40, 39, 77, 78 and 79.
The merged files match the approved head. Gitea and the local clone no longer have the group J branch.
The [second review](https://git.hemmalab.se/scuttle/tuifile/pulls/76#issuecomment-2513) confirmed the three fixes from the first review.
The workspace had 1,039 passes and two ignored tests. The reviewer also ran the bind mount test in two private namespaces.

## Open problems

Gitea had no open PR at this handoff. [Milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22) has six open issues.

- Group K: A child disappears during the upload scan (71). Retry fails after a source change (67).
- Synchronization: A hidden mount (72), archive roots with a bind mount (73), a missing archive (74) and a directory read error (80).
- UAT 18 remains open.

## Next step

Act as the independent reviewer. Another agent implements the fixes.

1. Check the open PRs and milestone 22 in Gitea. The planned branch for group K is `fix/review-22-upload`.
2. If no PR is ready, report the open issues. Then stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md` for one PR at a time.
4. Check the base and head before tests. Ask Opus to review each change to the move code.
5. For issue 71, remove a child after `read_dir` but before the metadata read. Check the other entries and other read errors.
6. For issue 67, change the source during the upload. Select Retry. Check the server bytes and the stamp before removal.
7. Run additional tests with disposable data. Use controlled events instead of delays.
8. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
9. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `AGENTS.md` and `docs/STATUS.md`: Project rules and current state.
- `docs/REVIEW-22.md`: Reviewer procedure, group K tests and Gitea API instructions.
- `docs/PLAN.md`: Integrity of files and remote file systems.
- `crates/tuifile-core/src/ops/upload.rs`: The scan, upload, test server and stamp check.
- `crates/tuifile-core/src/ops/remove.rs`: The stamp and source removal.
- `docs/RELEASE.md`: Checks and publication after a merge.
