# Handoff 0112: Independent review after group M

## Goal

Merge group M of milestone 22. Prepare the independent review of group N.

## Commits

- `466fa55`: Require a complete move after Retry (84).
- `db246c0` and `3f14e76`: Count the bytes once after a failed rename (81).
- `fd9230f`: Approved head of [PR 91](https://git.hemmalab.se/scuttle/tuifile/pulls/91).
- `0c42e8d`: Gitea merged PR 91 into `main`.
- `docs: Prepare the reviewer handoff after PR #91`: This handoff.

## State

Gitea closed issues 84 and 81. The merged files match the approved head.
The [review](https://git.hemmalab.se/scuttle/tuifile/pulls/91#issuecomment-2694) covered a failed rename and a late conflict with Skip and Stop.
The workspace had 1,047 passes and two ignored tests. All other checks passed.
Gitea had no open PR after the merge.

## Open problems

- Group N: A flat delete counts a missing directory as a skip (85).
- Group N: A process can hold a copy of a closed instance socket (86).
- Separate [issue 92](https://git.hemmalab.se/scuttle/tuifile/issues/92): Progress showed 18 of 5 bytes when the source grew before Retry.
- UAT 18 remains open.

## Next step

Act as the independent reviewer. Another agent implements the fixes.

1. Check the open PRs and milestone 22 in Gitea. The planned branch is `fix/review-22-sync-3`.
2. If no PR is ready, report the open issues. Then stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md`. Verify the base and head before tests.
4. Ask the user before a command that needs more than one minute.
5. For issue 85, remove an empty directory after a flat preview. Check for zero skips.
6. Repeat with a new child instead. Check that the job preserves the child.
7. For issue 86, let a child process hold a copy of the old socket. Control when the child exits.
8. Check that `Server::bind` succeeds after the child exits. Check that an active instance keeps its socket.
9. Ask Opus to review the sync changes. Report each new defect on Gitea.
10. Post the verdict on the PR. Give the user the comment URL.
11. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `AGENTS.md` and `docs/STATUS.md`: Project rules and current state.
- `docs/REVIEW-22.md`: Reviewer procedure, group N tests and Gitea API instructions.
- `docs/PLAN.md`: Synchronization, file integrity and single-instance mode.
- `crates/tuifile-core/src/ops/sync.rs`: Flat deletes and skip counts.
- `crates/tuifile-core/src/instance.rs`: `Server::bind` and socket tests.
- `docs/RELEASE.md`: Checks and publication after a merge.
