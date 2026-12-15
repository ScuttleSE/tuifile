# Handoff 0079: Code review after milestone 20

## Goal

Review the code at `088a312`. Open one Gitea issue for each problem.

## Commits

- `docs: Record the code review after milestone 20` (this handoff)

## State

The workspace tests passed. The test runner skipped one test.
The review used the source code. The reviewers did not run the manual
tests in the issues.

## Open problems

[Gitea milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22)
contains issues 6 to 25. Each issue has an area and a priority.
Issues 13 and 16 to 18 describe possible data loss during moves and
synchronization.

## Next step

Do UAT 18 with the user. When the user selects work from the review,
start with issue 13. Test a change to the same source file after the
copy. Make sure that the move keeps the changed file.

## Files to read

- `docs/STATUS.md`: The current milestone and the UAT.
- `docs/PLAN.md`: The rules for file integrity.
- `crates/tuifile-core/src/ops/run.rs`: The removal of source files.
- `crates/tuifile-core/src/ops/remove.rs`: The check before removal.
- `crates/tuifile-core/tests/ops.rs`: The tests for moves.
