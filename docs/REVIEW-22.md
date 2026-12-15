# Code review after milestone 20: plan for pull requests

[Gitea milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22)
contains 20 findings from the review of `088a312`. Eleven have high
priority. Nine have medium priority. The review used the source code.
The workspace had 947 passing tests and one ignored test.
The reviewers did not run the manual procedures in the issues.

**Start with A1.** A move can remove the only copy of a recent edit.
The other groups address synchronization, incorrect output, crashes,
lost session data and incorrect selections. Each row below specifies
one proposed pull request (PR). The row IDs are not Gitea PR numbers.

## Instructions for the agent

1. Read `AGENTS.md`, `docs/STATUS.md` and the latest handoff.
2. Select one row per session. Use the first available row in order unless the user selects another row.
3. Check the linked issues, comments and open PRs. Skip work that another PR covers.
4. Create a branch from the latest `origin/main`. Use a name such as `fix/13-move-source`.
5. Read the applicable rules in `docs/PLAN.md`. Use the source links in each issue to locate the code.
6. Write a regression test for each issue. Confirm the failure before the fix. Use disposable test directories.
7. If the test contradicts the report, post the evidence on the issue. Defer that fix until review.
8. Implement only the selected row. Use a separate commit for each fix. Reference the issue in the commit.
9. Follow the checks and review procedure below. Open one Gitea PR against `main`.
10. Return the PR URL and stop for review. Do not merge the PR or close the issues manually.

## A. Prevent data loss during moves and synchronization

All four issues have high priority. Keep A1 separate because it changes
source removal. A2 checks the plan before execution. A3 checks for
changes after the preview. Start A3 after A2 merges. This order lets
A3 use the plan checks from A2.

| PR | Issues and scope | Required evidence |
|---|---|---|
| A1 | [#13](https://git.hemmalab.se/scuttle/tuifile/issues/13) Preserve source edits during a cross-filesystem move. | Append data to the same inode after the copy and before removal. Check that the source retains the edit. Test with verification on and off. Check that an unchanged source still moves. |
| A2 | [#16](https://git.hemmalab.se/scuttle/tuifile/issues/16) Reject overlapping roots. [#18](https://git.hemmalab.se/scuttle/tuifile/issues/18) Prevent a parent delete and a child copy to that parent. | Test both nesting directions and both orders of action selection. Check the preview and the executor. An invalid plan must cause no writes or deletes. Test a valid plan with separate roots. |
| A3 | [#17](https://git.hemmalab.se/scuttle/tuifile/issues/17) Detect changes below a directory before recursive deletion. | Add one file and edit another after the preview. Keep both without fresh approval. Check that Skip and Stop preserve the changes. Retain the exclusions for hidden and filtered entries. |

## B. Preserve names, file content and session data

All issues in this group have high priority. B1 covers two dialogs
that convert paths to text. B2 and B3 use different archive readers.
Keep the change to the state file in B4 separate for compatibility tests.

| PR | Issues and scope | Required evidence |
|---|---|---|
| B1 | [#14](https://git.hemmalab.se/scuttle/tuifile/issues/14) Preserve destination spaces. [#21](https://git.hemmalab.se/scuttle/tuifile/issues/21) Preserve an unchanged non-UTF-8 name. | Test F5 and F6 with sibling directories `out` and `out ` (final space). Test F2 and the rename dialog with byte `0xff`. Compare the original name bytes after Enter. |
| B2 | [#6](https://git.hemmalab.se/scuttle/tuifile/issues/6) Extract TAR hard links with their content. | Extract only the alias of a nonempty member. Compare all bytes with the original. Require an error for an unresolved target. |
| B3 | [#10](https://git.hemmalab.se/scuttle/tuifile/issues/10) Read all Zstandard frames. | Compare the output of two complete frames with the concatenated input. Truncate the second frame. Check that extraction reports failure and preserves an existing destination. |
| B4 | [#23](https://git.hemmalab.se/scuttle/tuifile/issues/23) Save a session with a non-UTF-8 tab path. | Save and load an invalid UTF-8 path, an ordinary tab and a hotlist change together. Compare path bytes. Load a state file from the previous version. |

## C. Prevent viewer crashes and missing text

C1 and C2 can start independently. C2 groups two defects in the
mapping from wrapped rows to byte ranges. Keep the terminal search
fix separate from the Wayland viewer.

| PR | Issues and scope | Required evidence |
|---|---|---|
| C1 | [#8](https://git.hemmalab.se/scuttle/tuifile/issues/8) High: prevent an invalid slice in F3 search. | Search in both directions. Test an empty file, a query longer than the file and an exact match. Check the result and cursor position. |
| C2 | [#7](https://git.hemmalab.se/scuttle/tuifile/issues/7) High: invalidate stale wrap offsets. [#9](https://git.hemmalab.se/scuttle/tuifile/issues/9) Medium: display matches after byte 20,000. | Change the encoding of `éa` to Windows-1252 at constant width. Check each row boundary. Search for `MARKER` after 25,000 ASCII characters. Check that the last row shows the highlighted match. |

## D. Keep panel state and restore normal operations

These issues have medium priority. D1 tests two event orders in the
panel. D2 tests which tab owns a job. Keep D3 separate because the
device limit applies across jobs. D4 to D6 have independent tests.

| PR | Issues and scope | Required evidence |
|---|---|---|
| D1 | [#19](https://git.hemmalab.se/scuttle/tuifile/issues/19) Preserve selection across a pending sort. [#20](https://git.hemmalab.se/scuttle/tuifile/issues/20) Preserve marks across a filtered refresh. | Deliver `DirDone` before and after the last sort result. Select a file in the last batch. Refresh with one mark hidden by a filter. Clear the filter and check both marks. |
| D2 | [#22](https://git.hemmalab.se/scuttle/tuifile/issues/22) Apply job completion to the original tab. | Switch tabs, swap panels or close the source tab before completion. Check that unrelated marks and cursors stay intact. |
| D3 | [#12](https://git.hemmalab.se/scuttle/tuifile/issues/12) Count a destination symlink against the target device. | Set `jobs_per_device = 1`. Check that a direct path and a link from another disk share one slot. Check that separate devices can still run jobs concurrently. |
| D4 | [#15](https://git.hemmalab.se/scuttle/tuifile/issues/15) Reserve space for trash metadata names. | Test names of 245, 246 and 255 bytes. Repeat a name. Check that each metadata file records its original path and has a unique matching data file. |
| D5 | [#11](https://git.hemmalab.se/scuttle/tuifile/issues/11) Preserve literal `%` characters in saved remote paths. | Save and parse `report%20final`, `report final` and `100%`. Check that each path retains its exact name. |
| D6 | [#24](https://git.hemmalab.se/scuttle/tuifile/issues/24) Apply `-P` without paths. [#25](https://git.hemmalab.se/scuttle/tuifile/issues/25) Start config reload on the first run. | Test both panel choices against the opposite saved choice. Keep both saved directories. Start with an empty config root. Create the config directory and file. Check the first theme and a later edit without a restart. |

## Checks and PR description

Use controlled events for tests of timing. Avoid fixed delays. Ask Opus
to review changes to the job queue and the copy and move code.
Record the review result. Follow the UAT rules in `AGENTS.md` for
visible changes. Include the handoff on the work branch.

Run these checks before each commit. Apply the `AGENTS.md` exception
for `cargo deny` when necessary.

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask doclint
cargo deny check
```

Push only the work branch with `git push -u origin HEAD`.
Use the Gitea repository `scuttle/tuifile`. Include the row ID in the
PR title. Use the following description for each PR:

```markdown
## Issues
Fixes #13

## Cause and change
<Explain the failure and the rule that the fix enforces.>

## Evidence
<Give the regression test name and the results before and after the fix.>
<List the checks and their results. Give the reason for each skipped check.>

## Review
<Describe remaining risks, the Opus review if applicable, and any manual checks.>
```

Replace the example issue number. Use one `Fixes` line per complete
fix. For partial work, use `Refs` and comment on the issue with the
remaining work. Use Gitea for current status.
