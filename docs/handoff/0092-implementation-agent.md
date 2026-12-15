# Handoff 0092: Implementation of review groups E and F

## Goal

Prepare a new implementation agent for review groups E and F of
milestone 22.

## Commits

- `4111a4c` Merge of PR 50 (group D)
- `c82663a` docs: Prepare the reviewer handoff after PR #50
- `0da97db` ops: Count a destination link against its target device (fixes #12)
- `690f08b` app: Apply job completion to the source tab (fixes #22)
- `82f6408` panel: Keep the selection request until the last sort (fixes #19)
- `537b650` panel: Keep marks that a quick filter hides on reload (fixes #20)
- `86816bb` app: Keep the pending job selection of an inactive tab (refs #22, Opus review)
- `6441769` ops: Skip the link device test without a second device (refs #12, Opus review)
- `6d80394` docs: Update the handoff for the group E PR
- `1feedc1` app: Keep a job selection in the directory of the job (fixes #55)
- `a71cf84` app: Use a job selection in a refresh that runs (fixes #57)
- `8aef163` panel: Place a late job selection at once (refs #57, Opus review)
- `b782368` docs: Update the handoff after the first review of PR 54
- `5263c2d` app: Read again for a job selection after a refresh (fixes #58)
- This handoff.

## State

Group E is on the branch `fix/review-22-jobs`. One Gitea PR contains
it. Each issue has a regression test. Each test failed before its fix.
Opus approved the job queue changes. The first review asked for
changes for issues 55 and 57. The second round fixes them. Opus
approved the second round. The second review asked for a fix of
issue 58. The third round fixes it. Opus approved it. The PR waits
for the next review.

Gitea merged groups A (PR 27), B (PR 33), C (PR 45) and D (PR 50).

## Open problems

- Issue 52: the device of a file destination that is a link. Low priority.
- Issue 53: a dropped sort can keep an old selection request. Low priority.
- Issue 56: job completion stops a navigation in another tab. A later PR fixes it.
- Group F is not started.
- UAT 18 is pending.

## Next step

Wait for the review of the group E PR. Answer each review with "Answer
a review" in `docs/REVIEW-22.md`. Do not start group F before the user
merges group E.

## Files to read

- `docs/REVIEW-22.md`: The groups, the procedures, the lessons and the group E tests.
- `docs/PLAN.md`: The job queue, the integrity rules and the speed targets.
- `crates/tuifile/src/app.rs`: Job completion and the source tab.
- `crates/tuifile/src/panel.rs`: The tab number, the selection request and the marks.
- `crates/tuifile/src/ops.rs`: The device of a job.
