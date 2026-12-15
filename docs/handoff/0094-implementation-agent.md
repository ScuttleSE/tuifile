# Handoff 0094: Implementation of review groups F and G

## Goal

Prepare a new implementation agent for review groups F and G of
milestone 22.

## Commits

- `5c409da` Merge of PR 54 (group E)
- `0a21444` docs: Prepare the reviewer handoff after PR #54
- This handoff.
- `731d2ce` state: Keep non-UTF-8 paths in the state file (fixes 23)
- `1558f2b` connect: Encode the path of a saved connection (fixes 11)
- `179dbb9` startup: Apply -P when the command line has no path (fixes 24)
- `14b95ef` config: Watch a config directory that starts later (fixes 25)
- `bd530d4` connect: Refuse to save a connection to a non-UTF-8 path (refs 11)
- `e731d5d` config: Keep the old watch when a new watch fails (refs 25)
- `ee71979` config: Read a config that changes before the watch starts (fixes 61)

## State

Gitea merged groups A (PR 27), B (PR 33), C (PR 45), D (PR 50) and E
(PR 54). Group E closed issues 12, 22, 19, 20, 55, 57 and 58. Gitea
has no open PR. `docs/REVIEW-22.md` has the procedures, the lessons
from groups A to E and the tests for groups F and G.

Group F is on the branch `fix/review-22-startup` and in one PR. Each
issue has a regression test that failed before its fix. Opus reviewed
the four fixes and approved them. The last two commits fix two minor
findings of that review.

## Open problems

- The first independent review asked for issue 61. Commit `ee71979`
  fixes it. Group F waits for the second review.
- Issue 59: connections that old versions saved keep raw paths. The
  Opus review found it. It is not in group F.
- The manual tests of `-P` in a terminal and of the config reload in a
  window were not done. The tests in `app.rs` and `config_watch.rs`
  cover them.
- Group G contains the follow-ups from group E: issues 56, 53 and 52.
- UAT 18 is pending.

## Next step

Review group F, then answer the review with "Answer a review" in
`docs/REVIEW-22.md`. Before that work, an earlier agent did this: act as the implementation agent for group F on `fix/review-22-startup`.
Create the branch from the latest `origin/main`. Fix issue 23, then
issue 11, then issue 24, then issue 25. Use "Instructions for the
implementation agent" in `docs/REVIEW-22.md`. Write one commit and one
regression test for each issue. Confirm that each test fails before
the fix. Use a temporary config directory and a temporary state
directory. Test the cases in the group F table before you open the PR.
Ask Opus to review the changes. Update this handoff on the work branch.
Open one PR. Give the user the PR URL and stop. Answer each review with
"Answer a review" in `docs/REVIEW-22.md`. Do not start group G before
the user merges group F.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the group F tests.
- `docs/PLAN.md`: The state file, remote locations, command line options and config.
- `crates/tuifile/src/`: `state.rs`, `app.rs`, `app/connect.rs`, `cli.rs`, `main.rs`, `window/mod.rs` and `config_watch.rs`.
- `crates/tuifile-core/src/`: `location.rs`, `remote/url.rs`, `instance.rs` and `config.rs`.
- The source links in issues 23, 11, 24 and 25.
