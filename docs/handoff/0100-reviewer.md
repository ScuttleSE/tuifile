# Handoff 0100: Independent review after group H

## Goal

Merge group H of milestone 22. Prepare the next independent review.

## Commits

- `91354e7`: Fix issue 66 after the first review.
- `fa741d4`: Approved head of [PR 65](https://git.hemmalab.se/scuttle/tuifile/pulls/65).
- `3399133`: Gitea merged PR 65 into `main`.
- `docs: Prepare the reviewer handoff after PR #65`: This handoff.

## State

Groups A through H are complete. Gitea closed issues 59, 62 and 66.
The merged files match the approved head. Gitea and the local clone no longer have the group H branch.
The [second review](https://git.hemmalab.se/scuttle/tuifile/pulls/65#issuecomment-2313) confirmed all five path cases after a save and a new read.
The workspace had 1,022 passes and one ignored test.

## Open problems

At this handoff, Gitea had no open PR. The user did not select the next group.
[Milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22) has eight open issues:

- Remote transfers: 26 (source edits after upload) and 29 (spaces in the destination).
- Synchronization: 31 (directory deletion), 32 (remote roots), 39 (hidden deletes), 40 (Skip), 41 (bind mounts) and 44 (root checks).

An old raw name such as `%41` can look like an encoded character. The parser decodes it.
UAT 18 is pending.

## Next step

Act as the independent reviewer for milestone 22. Another agent implements the fixes.

1. Check the open PRs and milestone 22 in Gitea.
2. If no PR is ready, report the remaining issues and stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md` for one PR at a time.
4. Use the linked issues for the regression cases if the group has no test table.
5. Check the base and head before tests. Use disposable data for independent tests.
6. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
7. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `AGENTS.md` and `docs/STATUS.md`: Project rules and current state.
- `docs/REVIEW-22.md`: Review procedure, checks and Gitea API instructions.
- `docs/PLAN.md`: Integrity of files, remote file systems and synchronization.
- `docs/RELEASE.md`: Checks and publication after a merge.
