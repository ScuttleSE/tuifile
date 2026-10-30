# Handoff 0041: Milestone 9, UAT 09

## Goal

Prepare UAT 09 for milestone 9 (search, multi-rename, compare and
preview panel).

## Commits

- `179008c` xtask: Add test data for milestone 9
- The commit "docs: Write UAT 09 and handoff 0041" follows it.

## State

All steps 9.1 to 9.7 are complete. All checks pass. The UAT is ready
and its result is Open.

- `cargo xtask demo-dir` calls `xtask/src/demo9.rs`. The module makes
  `compare/left`, `compare/right`, `rename/` and `find/`. The compare
  files have fixed times (14 November 2023, one hour later for the
  newer files). `find/` has 2009 files, five with `needle`.
- `docs/uat/09-search-rename-compare.md` has 29 tests and the known
  limits from the handoffs 0035 to 0040.
- `docs/STATUS.md` has the UAT 09 row with the result Open.

## Open problems

- The Opus review of `JobSpec::Compare`, `run_compare` and the earlier
  job queue change is open (see handoffs 0039 and 0040).
- The known limits in the UAT document are open.

## Next step

Wait for the UAT results from the user. Write each problem as a task in
the section "Changes from this UAT". Fix each problem in its own
commit. When the user approves, set the result to "Approved" and set
milestone 9 to Complete in `docs/STATUS.md`. Do not start milestone 10
before the approval.

## Files to read

- `docs/uat/09-search-rename-compare.md`: the tests and the results.
- `docs/handoff/0040-step-9-7-preview-panel.md`: the open problems.
