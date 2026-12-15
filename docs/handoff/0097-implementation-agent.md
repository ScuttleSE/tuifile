# Handoff 0097: Implementation of review group G

## Goal

Fix review group G of milestone 22: issues 56, 53 and 52. Open one PR.

## Commits

- `a64548e` panel: Keep a navigation when a job reloads a tab (fixes 56)
- `5b53110` panel: End a selection request that no sort can use (fixes 53)
- `a99d079` ops: Use the correct device for a link in the job queue (fixes 52)
- `7e4f708` panel: Keep a selection request when a scroll keeps the cursor (refs 53)
- `214e0c0` panel: Keep the job name in a navigation to the same directory (refs 56)
- This handoff.

## State

The branch `fix/review-22-followups` has the fixes and one regression
test for each issue. Each test failed before its fix. Opus reviewed
the first three commits and approved them. The last two commits apply
its findings. The PR for group G waits for the independent review.

## Open problems

- Issue 53 also tells that `job_done` compares locations exactly. A
  different spelling of the same directory does not clear the marks.
  The expected result of the issue does not include this. It is not
  changed.
- Group H is not started: issues 59 and 62.
- UAT 18 is pending.

## Next step

Wait for the independent review of the PR for group G. Answer each
review with "Answer a review" in `docs/REVIEW-22.md`. Start group H on
`fix/review-22-config` only after the user merges group G.

## Files to read

- `docs/REVIEW-22.md`: The procedures and the tests of groups G and H.
- `crates/tuifile/src/panel.rs`: `Tab::reload`, `end_select` and `apply_sort`.
- `crates/tuifile/src/ops.rs`: `device_key` and its helpers.
