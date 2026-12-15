# Handoff 0091: Independent review after group D

## Goal

Merge group D of milestone 22. Prepare the independent review of group E.

## Commits

- `d0e4ab7`: The approved head of [PR 50](https://git.hemmalab.se/scuttle/tuifile/pulls/50).
- `4111a4c`: Gitea merged PR 50 into `main`.
- `docs: Prepare the reviewer handoff after PR #50`: This handoff.

## State

Gitea closed issues 7, 8, 9 and 51. The merged files match the approved head.
Gitea and the local clone no longer have the group D branch.
The [final review](https://git.hemmalab.se/scuttle/tuifile/pulls/50#issuecomment-1882)
records three independent tests of the fix for issue 51. All passed.
The workspace had 996 passes and one ignored test.

## Open problems

- Gitea had no open PR at the time of this handoff.
- The reviewer did not test the viewer in a Wayland window. UAT 18 is pending.

## Next step

Act as the independent reviewer for milestone 22. Check Gitea for the
group E PR on `fix/review-22-jobs`. If no PR is ready, stop.
Another agent implements the fixes.

1. Follow the reviewer procedure in `docs/REVIEW-22.md`.
2. Ask Opus to review each change to the job queue.
3. Test issue 12 with a direct path and a symlink from another disk. Check concurrency on separate devices.
4. Test issue 22 after a tab change, a panel swap and closure of the original tab.
5. Test issue 19 with `DirDone` before and after the last sort result. Select a file in the last batch.
6. Test issue 20 with a filter that hides one mark during refresh. Clear the filter. Check both marks.
7. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
8. Wait for an explicit merge request from the user. Approval alone does not permit a merge.

## Files to read

- `docs/REVIEW-22.md`: The reviewer procedure, group E tests and Gitea API tokens.
- `docs/PLAN.md`: The job queue, file integrity and response targets.
- `crates/tuifile/src/app.rs`: The handlers for job completion, directory entries and sort results.
- The source files in the group E PR and the links in issues 12, 22, 19 and 20.
