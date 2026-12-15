# Handoff 0095: Independent review after group F

## Goal

Merge group F of milestone 22. Prepare the independent review of group G.

## Commits

- `ee71979`: The fix for issue 61 after the first review.
- `b1ce75d`: The approved head of [PR 60](https://git.hemmalab.se/scuttle/tuifile/pulls/60).
- `39b4e1e`: Gitea merged PR 60 into `main`.
- `docs: Prepare the reviewer handoff after PR #60`: This handoff.

## State

The merged files match the approved head. Gitea closed issues 23, 11, 24, 25 and 61.
Gitea and the local clone no longer have the group F branch.
The [second review](https://git.hemmalab.se/scuttle/tuifile/pulls/60#issuecomment-2174)
confirmed that the program reads a config file that appears between the first read and the start of the watch.
The workspace had 1,013 passes and one ignored test.

## Open problems

- Group G covers issues 56, 53 and 52. Gitea had no open PR at the time of this handoff.
- Issue 59 covers old connection URLs. Issue 62 covers two error dialogs for one invalid config file.
- UAT 18 is pending.

## Next step

Act as the independent reviewer for milestone 22. Another agent implements the fixes.

1. Check Gitea for a PR from `fix/review-22-followups` to `main`.
2. If no PR is ready, report that result and stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md`. Verify the base and head before tests.
4. For [issue 56](https://git.hemmalab.se/scuttle/tuifile/issues/56), start a job in directory A. Navigate a second tab into A/b.
   Deliver job completion before the first batch. Check that the tab stays in A/b after all reads.
5. For [issue 53](https://git.hemmalab.se/scuttle/tuifile/issues/53), deliver a stale sort after `DirDone`. Move the cursor.
   Check that a later sort keeps the new selection. Also check a valid pending sort.
6. For [issue 52](https://git.hemmalab.se/scuttle/tuifile/issues/52), use a link to another device. Test Split, Combine and Pack.
   Check the device of the parent directory. Test VfsDelete and VfsRename on a local link. Check the device of the link.
7. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
8. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `docs/REVIEW-22.md`: The reviewer procedure, group G tests and Gitea API instructions.
- `docs/PLAN.md`: Job limits, tabs, selection and file integrity.
- `crates/tuifile/src/app.rs` and `crates/tuifile/src/panel.rs`: Job completion, navigation and sort results.
- The PR diff and the source references in issues 56, 53 and 52: Device selection and regression tests.
