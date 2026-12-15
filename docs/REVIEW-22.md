# Code review after milestone 20: plan for pull requests

[Gitea milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22)
contains 20 findings from the review of `088a312`. Eleven have high
priority. Nine have medium priority. The review used the source code.
The workspace had 947 passing tests and one ignored test.
The reviewers did not run the manual procedures in the issues.

**Start with group A, issue 13.** A move can remove the only copy of a
recent edit. Open six pull requests (PRs), one per group. Each group
contains two to four issues. The letters identify groups, not Gitea PR numbers.

| Group | PR scope | Issues in commit order | Branch |
|---|---|---|---|
| A | Local file operations | #13, #14, #21, #15 | `fix/review-22-local` |
| B | Synchronization | #16, #18, #17 | `fix/review-22-sync` |
| C | Archive extraction | #6, #10 | `fix/review-22-archives` |
| D | Viewer search and text display | #8, #7, #9 | `fix/review-22-viewer` |
| E | Jobs and panel state | #12, #22, #19, #20 | `fix/review-22-jobs` |
| F | Saved settings and startup | #23, #11, #24, #25 | `fix/review-22-startup` |

## Instructions for the agent

1. Read `AGENTS.md`, `docs/STATUS.md` and the latest handoff.
2. Select one group per session. Use the first available group unless the user selects another group.
3. Check the linked issues, comments and open PRs. Skip work that another PR covers.
4. Create the branch in the table from the latest `origin/main`.
5. Read the applicable rules in `docs/PLAN.md`. Use the source links in each issue to locate the code.
6. Write a regression test for each issue. Confirm the failure before the fix. Use disposable test directories.
7. If the test contradicts the report, post the evidence on the issue. Defer that fix until review.
8. Implement the group in the specified order. Commit each fix with its tests. Reference one issue per commit.
9. Follow the checks and review procedure below. Open one Gitea PR for the group against `main`.
10. Return the PR URL and stop for review. Do not merge the PR or close the issues manually.

## A. Local file operations

Check the source and destination after each operation. Compare file
names as bytes. A correct display name alone does not prove that the
operation used the correct path.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| High | [#13](https://git.hemmalab.se/scuttle/tuifile/issues/13) Preserve source edits during a cross-filesystem move. | Append data to the same inode after the copy and before removal. Check that the source retains the edit. Test with verification on and off. Check that an unchanged source still moves. |
| High | [#14](https://git.hemmalab.se/scuttle/tuifile/issues/14) Preserve destination spaces. | Test F5 and F6 with sibling directories `out` and `out ` (final space). Check which directory receives the file. |
| High | [#21](https://git.hemmalab.se/scuttle/tuifile/issues/21) Preserve an unchanged non-UTF-8 name. | Test F2 and the rename dialog with byte `0xff`. Compare the original name bytes after Enter. |
| Medium | [#15](https://git.hemmalab.se/scuttle/tuifile/issues/15) Reserve space for trash metadata names. | Test names of 245, 246 and 255 bytes. Repeat a name. Check that each metadata file records its original path and has a unique matching data file. |

## B. Synchronization

Check the plan before execution for issues 16 and 18. Then check for
changes after the preview for issue 17. Test the preview and the executor.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| High | [#16](https://git.hemmalab.se/scuttle/tuifile/issues/16) Reject overlapping roots. | Test both nesting directions. An invalid plan must cause no writes or deletes. Test a valid plan with separate roots. |
| High | [#18](https://git.hemmalab.se/scuttle/tuifile/issues/18) Prevent a parent delete and a child copy to that parent. | Test both orders of action selection. Verify that the job cannot delete its own copy. |
| High | [#17](https://git.hemmalab.se/scuttle/tuifile/issues/17) Detect changes below a directory before recursive deletion. | Add one file and edit another after the preview. Keep both without fresh approval. Check that Skip and Stop preserve the changes. Retain the exclusions for hidden and filtered entries. |

## C. Archive extraction

| Priority | Issue and scope | Required evidence |
|---|---|---|
| High | [#6](https://git.hemmalab.se/scuttle/tuifile/issues/6) Extract TAR hard links with their content. | Extract only the alias of a nonempty member. Compare all bytes with the original. Require an error for an unresolved target. |
| High | [#10](https://git.hemmalab.se/scuttle/tuifile/issues/10) Read all Zstandard frames. | Compare the output of two complete frames with the concatenated input. Truncate the second frame. Check that extraction reports failure and preserves an existing destination. |

## D. Viewer search and text display

| Priority | Issue and scope | Required evidence |
|---|---|---|
| High | [#8](https://git.hemmalab.se/scuttle/tuifile/issues/8) Prevent an invalid slice in F3 search. | Search in both directions. Test an empty file, a query longer than the file and an exact match. Check the result and cursor position. |
| High | [#7](https://git.hemmalab.se/scuttle/tuifile/issues/7) Invalidate stale wrap offsets. | Change the encoding of `éa` to Windows-1252 at constant width. Check each row boundary. |
| Medium | [#9](https://git.hemmalab.se/scuttle/tuifile/issues/9) Display matches after byte 20,000. | Search for `MARKER` after 25,000 ASCII characters. Check that the last row shows the highlighted match. |

## E. Jobs and panel state

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Medium | [#12](https://git.hemmalab.se/scuttle/tuifile/issues/12) Count a destination symlink against the target device. | Set `jobs_per_device = 1`. Check that a direct path and a link from another disk share one slot. Check that separate devices can still run jobs concurrently. |
| Medium | [#22](https://git.hemmalab.se/scuttle/tuifile/issues/22) Apply job completion to the original tab. | Switch tabs, swap panels or close the source tab before completion. Check that unrelated marks and cursors stay intact. |
| Medium | [#19](https://git.hemmalab.se/scuttle/tuifile/issues/19) Preserve selection across a pending sort. | Deliver `DirDone` before and after the last sort result. Select a file in the last batch. |
| Medium | [#20](https://git.hemmalab.se/scuttle/tuifile/issues/20) Preserve marks across a filtered refresh. | Refresh with one mark hidden by a filter. Clear the filter and check both marks. |

## F. Saved settings and startup

| Priority | Issue and scope | Required evidence |
|---|---|---|
| High | [#23](https://git.hemmalab.se/scuttle/tuifile/issues/23) Save a session with a non-UTF-8 tab path. | Save and load an invalid UTF-8 path, an ordinary tab and a hotlist change together. Compare path bytes. Load a state file from the previous version. |
| Medium | [#11](https://git.hemmalab.se/scuttle/tuifile/issues/11) Preserve literal `%` characters in saved remote paths. | Save and parse `report%20final`, `report final` and `100%`. Check that each path retains its exact name. |
| Medium | [#24](https://git.hemmalab.se/scuttle/tuifile/issues/24) Apply `-P` without paths. | Test both panel choices against the opposite saved choice. Keep both saved directories. |
| Medium | [#25](https://git.hemmalab.se/scuttle/tuifile/issues/25) Start config reload on the first run. | Start with an empty config root. Create the config directory and file. Check the first theme and a later edit without a restart. |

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
Use the Gitea repository `scuttle/tuifile`. Include the group letter in the
PR title. Use the following description for each PR:

```markdown
## Issues
Fixes #13
Fixes #14
Fixes #21
Fixes #15

## Cause and change
<Explain the failure and the rule that the fix enforces.>

## Evidence
<List each issue, commit, regression test and result before and after the fix.>
<List the checks and their results. Give the reason for each skipped check.>

## Review
<Describe remaining risks, the Opus review if applicable, and any manual checks.>
```

Replace the example issue numbers. Use one `Fixes` line per complete
fix. For partial work, use `Refs` and comment on the issue with the
remaining work. Use Gitea for current status.
