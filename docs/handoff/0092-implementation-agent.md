# Handoff 0092: Implementation of review groups E and F

## Goal

Prepare a new implementation agent for review groups E and F of
milestone 22.

## Commits

- `4111a4c` Merge of PR 50 (group D)
- `c82663a` docs: Prepare the reviewer handoff after PR #50
- This handoff.

## State

Gitea merged groups A (PR 27), B (PR 33), C (PR 45) and D (PR 50).
Group D closed issues 7, 8, 9 and 51. `docs/REVIEW-22.md` has the
procedures and the lessons from groups A to D. The reviewer handoff is
`docs/handoff/0091-reviewer.md`.

## Open problems

- Groups E and F are not started. Gitea has no open PR.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group E on `fix/review-22-jobs`.
Create the branch from the latest `origin/main`. Fix issue 12, then
issue 22, then issue 19, then issue 20. Use "Instructions for the
implementation agent" in `docs/REVIEW-22.md`. Write one commit and one
regression test for each issue. Confirm that each test fails before
the fix. Ask Opus to review each change to the job queue. Update this
handoff on the work branch. Open one PR. Give the user the PR URL and
stop. Answer each review with "Answer a review" in `docs/REVIEW-22.md`.
Do not start group F before the user merges group E.

## Files to read

- `docs/REVIEW-22.md`: The groups, the procedures, the lessons and the group E tests.
- `docs/PLAN.md`: The job queue, the integrity rules and the speed targets.
- `crates/tuifile/src/app.rs`: Job completion, directory batches and sort results.
- The source links in issues 12, 22, 19 and 20.
