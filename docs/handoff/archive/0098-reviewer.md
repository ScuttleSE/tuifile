# Handoff 0098: Independent review after group G

## Goal

Merge group G of milestone 22. Prepare the independent review of group H.

## Commits

- `5fa69b1`: The fix for issue 64 after the first review.
- `f233603`: The approved head of [PR 63](https://git.hemmalab.se/scuttle/tuifile/pulls/63).
- `67816f8`: Gitea merged PR 63 into `main`.
- `docs: Prepare the reviewer handoff after PR #63`: This handoff.

## State

The merged files match the approved head. Gitea closed issues 52, 53, 56 and 64.
Gitea and the local clone no longer have the group G branch.
The [second review](https://git.hemmalab.se/scuttle/tuifile/pulls/63#issuecomment-2232) confirmed that a refresh keeps the new cursor position.
All seven independent cases passed. The workspace had 1,019 passes and one ignored test.

## Open problems

- Group H covers issues 59 and 62. Gitea had no open PR at the time of this handoff.
- Issue 53 also describes different paths to the same directory. Group G did not change that comparison.
- UAT 18 is pending.

## Next step

Act as the independent reviewer for milestone 22. Another agent implements the fixes.

1. Check Gitea for a PR from `fix/review-22-config` to `main`.
2. If no PR is ready, report that result and stop.
3. Follow the reviewer procedure in `docs/REVIEW-22.md`. Verify the base and head before tests.
4. For [issue 59](https://git.hemmalab.se/scuttle/tuifile/issues/59), load old connections with `report final` and `100%`. Check each exact path.
   Save each connection again. Check for duplicate entries. Also test the literal name `report%20final` from issue 11.
5. For [issue 62](https://git.hemmalab.se/scuttle/tuifile/issues/62), put `theme = [` in a temporary config file before startup.
   Check for one error dialog after `App::configure` and again after the first `ConfigLoaded` event.
   Change the file to a different error. Check for a new dialog.
   Repeat the test for issue 61 with a file that appears before the watch starts.
6. Report each new defect on Gitea. Post the verdict on the PR. Give the user the comment URL.
7. Wait for explicit merge instructions for that PR. Use the Gitea API with `GITEA_REPO_RW_TOKEN` for the merge.

## Files to read

- `docs/REVIEW-22.md`: Reviewer procedure, group H tests and Gitea API instructions.
- `docs/PLAN.md`: Saved settings and startup.
- `crates/tuifile/src/app/connect.rs`: Saved connection URLs.
- `crates/tuifile/src/app.rs` and `crates/tuifile/src/config_watch.rs`: Startup, config events and dialogs.
