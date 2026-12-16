# Handoff 0106: Independent review after group K

## Goal

Merge group K of milestone 22. Prepare the independent review of group L.

## Commits

- `1a0d2f9` and `d175014`: Skip a child that disappears during the scan (issue 71).
- `fe2545f`: Upload the changed source on Retry (issue 67).
- `58a582c` and `ff2d623`: Use the same local metadata for the entry and the stamp (issue 83).
- `b9512d6`: Approved head of [PR 82](https://git.hemmalab.se/scuttle/tuifile/pulls/82).
- `a7069e4`: Gitea merged PR 82 into `main`.
- `docs: Prepare the reviewer handoff after PR #82`: This handoff.

## State

Groups A through K are complete. Gitea closed issues 71, 67 and 83.
The merged files match the approved head. Gitea and the local clone no longer have the group K branch.
The [second review](https://git.hemmalab.se/scuttle/tuifile/pulls/82#issuecomment-2572) confirmed that the replacement kept mode `0600`, its bytes and its modification time.
The reviewer tested Retry, the root scan and the child scan. The workspace had 1,042 passes and two ignored tests.

## Open problems

Gitea had no open PR at this handoff. [Milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22) has six open issues.

- Group L: A missing archive (74), archive roots with a bind mount (73), a hidden mount (72) and a directory read error (80).
- Group L also includes the socket test (75). Gitea lists it without a milestone.
- Upload: A failed rename counts bytes twice (81). A Retry test can pass without an upload (84).
- UAT 18 remains open.

## Next step

Act as the independent reviewer. Another agent implements the fixes.

1. Check open PRs and milestone 22 in Gitea. The planned branch for group L is `fix/review-22-sync-2`.
2. If no PR is ready, report the open issues. Then stop.
3. Follow the reviewer procedure and group L table in `docs/REVIEW-22.md`. Review one PR at a time.
4. Ask the user before any command that needs more than one minute. Check the base and head before tests.
5. Remove the archive after the preview. Check that the job stops before the first change.
6. Test archive aliases and hidden mounts in private namespaces with `unshare -rm`. Check the parser separately.
7. Force a directory read error without preview entries. Test Retry, Skip and Stop with disposable data.
8. Check the cause of the socket test failure. Run the library tests ten times for issue 75.
9. Ask Opus to review each change to the sync job.
10. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
11. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `AGENTS.md` and `docs/STATUS.md`: Project rules and current state.
- `docs/REVIEW-22.md`: Reviewer procedure, group L tests and Gitea API instructions.
- `docs/PLAN.md`: Integrity of files and synchronization.
- `crates/tuifile-core/src/ops/sync.rs`: `check_roots`, `same_tree`, `fs_key`, `delete_dir` and the bind mount test.
- `crates/tuifile-core/src/instance.rs`: `bind_replaces_old_socket`.
- `docs/RELEASE.md`: Checks and publication after a merge.
