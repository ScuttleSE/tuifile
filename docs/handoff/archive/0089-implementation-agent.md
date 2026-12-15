# Handoff 0089: Implementation of review groups D to F

## Goal

Prepare a new implementation agent for review groups D, E and F of
milestone 22.

## Commits

- `cefbd1f` scripts: Move the slow checks to a pre-push hook
- `70f4c52` Merge of PR 45 (group C)
- `d898147` docs: Prepare the reviewer handoff after PR #45
- This handoff.

## State

Gitea merged groups A (PR 27), B (PR 33) and C (PR 45). Group C closed
issues 6, 10 and 46 to 49. The hook `pre-commit` runs `fmt`, `clippy`
and `doclint`. The hook `pre-push` runs all checks. `docs/REVIEW-22.md`
has the procedures and the lessons from groups A, B and C. The
reviewer handoff is `docs/handoff/0088-reviewer.md`.

## Open problems

- Groups D, E and F are not started. Gitea has no open PR.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group D on `fix/review-22-viewer`.
Create the branch from the latest `origin/main`. Fix issue 8, then
issue 7, then issue 9. Use "Instructions for the implementation agent"
in `docs/REVIEW-22.md`. Write one commit and one regression test for
each issue. Open one PR. Give the user the PR URL and stop. Do not start
group E before the user merges group D.

## Files to read

- `docs/REVIEW-22.md`: The groups, the procedures, the lessons and the group D tests.
- `docs/PLAN.md`: The viewer design and keys.
- `crates/tuifile/src/viewer.rs` and `crates/tuifile/src/app.rs`: F3 search and cursor position.
- `crates/tuifile-view/src/app.rs` and `crates/tuifile-view/src/views.rs`: Encoding, wrap and display.
- `crates/tuifile-view/src/search.rs`: Match offsets.
