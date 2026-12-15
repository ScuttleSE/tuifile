# Handoff 0099: Implementation of review group H

## Goal

Prepare a new implementation agent for review group H of milestone 22.

## Commits

- `67816f8` Merge of PR 63 (group G)
- `47b4457` docs: Prepare the reviewer handoff after PR #63
- This handoff.
- `5ca5363` connect: Open old saved connections with raw paths (fixes #59)
- `f113fb6` config: Show one dialog for an unchanged invalid config (fixes #62)
- `ee41374` config: Show a status message for unchanged config errors (refs #62)
- `91354e7` connect: Keep the meaning of a valid saved URL (fixes #66)

## State

Gitea merged groups A to G. Group G closed issues 56, 53, 52 and 64.
Gitea has no open PR. `docs/REVIEW-22.md` has the procedures, the
lessons and the tests for group H. The reviewer reads
`docs/handoff/archive/0098-reviewer.md`.

## Open problems

- Group H is in a PR on `fix/review-22-config`. The PR waits for review.
- Issue 59: a raw old path that is a valid percent code, for example
  `%41`, is decoded. Only a character that is not valid in a URL makes
  the full path raw.
- Issue 62: the first reload does not show a part of the start errors
  again. The status bar shows a message in this case.
- Issue 53 also describes different paths to the same directory.
  Group G did not change that comparison.
- Milestone 22 has more open issues without a group, for example 26,
  29, 31, 32, 39, 40, 41 and 44. Propose groups for them to the user
  after group H.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group H on `fix/review-22-config`.
Create the branch from the latest `origin/main`. Fix issue 59, then
issue 62. Use "Instructions for the implementation agent" in
`docs/REVIEW-22.md`. Write one commit and one regression test for each
issue. Confirm that each test fails before the fix. For issue 62, test
each step of the start: the read of the settings, `App::configure`,
`App::start` and the first `ConfigLoaded`. Ask Opus to review the
changes. Update this handoff on the work branch. Open one PR. Give the
user the PR URL and stop. Answer each review with "Answer a review" in
`docs/REVIEW-22.md`.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the group H tests.
- `docs/PLAN.md`: Saved settings and startup.
- `crates/tuifile/src/app/connect.rs`: Saved connection URLs.
- `crates/tuifile/src/app.rs` and `crates/tuifile/src/config_watch.rs`: Startup, config events and dialogs.
- The source links in issues 59 and 62.
