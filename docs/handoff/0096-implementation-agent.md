# Handoff 0096: Implementation of review groups G and H

## Goal

Prepare a new implementation agent for review groups G and H of
milestone 22.

## Commits

- `39b4e1e` Merge of PR 60 (group F)
- `dd6c95a` docs: Prepare the reviewer handoff after PR #60
- This handoff.

## State

Gitea merged groups A to F. Group F closed issues 23, 11, 24, 25 and
61. Gitea has no open PR. `docs/REVIEW-22.md` has the procedures, the
lessons from groups A to F and the tests for groups G and H. The
reviewer reads `docs/handoff/0095-reviewer.md`.

## Open problems

- Group G is not started: issues 56, 53 and 52.
- Group H is not started: issues 59 and 62, from the reviews of group F.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group G on
`fix/review-22-followups`. Create the branch from the latest
`origin/main`. Fix issue 56, then issue 53, then issue 52. Use
"Instructions for the implementation agent" in `docs/REVIEW-22.md`.
Write one commit and one regression test for each issue. Confirm that
each test fails before the fix. Control the order of the job, read and
sort events. Use `settle_all` for inactive tabs. Issue 52 changes the
device key of the job queue. Ask Opus to review the changes. Update this
handoff on the work branch. Open one PR. Give the user the PR URL and
stop. Answer each review with "Answer a review" in `docs/REVIEW-22.md`.
Do not start group H before the user merges group G.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the group G tests.
- `docs/PLAN.md`: The job queue, the device limit, tabs and selection.
- `crates/tuifile/src/`: `app.rs`, `panel.rs` and `ops/`.
- The source links in issues 56, 53 and 52.
