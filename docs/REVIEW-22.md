# Code review after milestone 20: plan for pull requests

[Gitea milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22)
contains 20 findings from the review of `088a312`. Eleven have high
priority. Nine have medium priority. The review used the source code.
The workspace had 947 passing tests and one ignored test.
The reviewers did not run the manual procedures in the issues.

**Groups A through P are complete. Group Q is in review.** Check Gitea for the next PR.
The [group Q handoff](handoff/0118-review-22-group-q.md) gives the state.
The [reviewer handoff](handoff/0115-reviewer.md) gives the status after group N.
Use the [implementation instructions](#instructions-for-the-implementation-agent) for the fixes.
Each group has one pull request (PR). The letters identify groups, not
Gitea PR numbers. Check Gitea for the current state.

| Group | PR scope | Issues in commit order | Branch or merged PR |
|---|---|---|---|
| A | Local file operations | #13, #14, #21, #15 | [Merged PR #27](https://git.hemmalab.se/scuttle/tuifile/pulls/27) |
| B | Synchronization | #16, #18, #17 | [Merged PR #33](https://git.hemmalab.se/scuttle/tuifile/pulls/33) |
| C | Archive extraction | #6, #10, #46, #49, #47, #48 | [Merged PR #45](https://git.hemmalab.se/scuttle/tuifile/pulls/45) |
| D | Viewer search and text display | #8, #7, #9, #51 | [Merged PR #50](https://git.hemmalab.se/scuttle/tuifile/pulls/50) |
| E | Jobs and panel state | #12, #22, #19, #20, #55, #57, #58 | [Merged PR #54](https://git.hemmalab.se/scuttle/tuifile/pulls/54) |
| F | Saved settings and startup | #23, #11, #24, #25, #61 | [Merged PR #60](https://git.hemmalab.se/scuttle/tuifile/pulls/60) |
| G | Follow-ups from group E | #56, #53, #52, #64 | [Merged PR #63](https://git.hemmalab.se/scuttle/tuifile/pulls/63) |
| H | Follow-ups from group F | #59, #62, #66 | [Merged PR #65](https://git.hemmalab.se/scuttle/tuifile/pulls/65) |
| I | Remote transfers | #29, #26, #70, #69 | [Merged PR #68](https://git.hemmalab.se/scuttle/tuifile/pulls/68) |
| J | Synchronization follow-ups | #44, #32, #41, #31, #40, #39, #77, #78, #79 | [Merged PR #76](https://git.hemmalab.se/scuttle/tuifile/pulls/76) |
| K | Follow-ups from group I | #71, #67, #83 | [Merged PR #82](https://git.hemmalab.se/scuttle/tuifile/pulls/82) |
| L | Follow-ups from group J and a test | #74, #73, #72, #80, #75, #88, #89, #90 | [Merged PR #87](https://git.hemmalab.se/scuttle/tuifile/pulls/87) |
| M | Follow-ups from group K | #84, #81 | [Merged PR #91](https://git.hemmalab.se/scuttle/tuifile/pulls/91) |
| N | Follow-ups from group L | #85, #86, #95 | [Merged PR #94](https://git.hemmalab.se/scuttle/tuifile/pulls/94) |
| O | Follow-up from group M | #92 | [Merged PR #97](https://git.hemmalab.se/scuttle/tuifile/pulls/97) |
| P | Follow-ups from group N | #93, #96, #98 | [Merged PR #97](https://git.hemmalab.se/scuttle/tuifile/pulls/97) |
| Q | Follow-ups from PR #97 | #100, #101, #99, #102 | `fix/review-22-upload-3` |

## Instructions for the independent reviewer

Another agent implements the fixes. Review one PR at a time. Keep the
implementation branch clean. Do not start the fixes for the next group.

1. Read `AGENTS.md`, `docs/STATUS.md` and the latest handoff.
2. Check the open PRs and milestone 22 in Gitea. Use the PR number that the user gives.
3. If no PR is ready, report the next group and stop. Do not assume a PR number.
4. Read the PR description, issue reports and previous review comments. Record the base and head hashes.
5. Fetch the PR head from `origin`. Verify that the checkout matches the head hash before testing.
6. Review `git diff <base>...<head>` against `docs/PLAN.md` and the tests in the group table.
7. For a second review, compare the last reviewed hash with the new head. Repeat each failed case.
8. Run the checks below. Use `cargo fmt --all -- --check` during review to avoid edits.
9. Test at least one independent failure case with disposable data. Check the result against the group table.
10. Remove only your temporary tests. Check `git status` for unexpected changes.
11. Check existing issues before reporting a defect. Create one issue per new defect with area, priority and kind labels.
12. Post a review comment on the PR. Include the reviewed hash, verdict, evidence, issue links and remaining risks.
13. Give the user the comment URL. Stop for changes or explicit merge instructions. Approval alone does not authorize a merge.

For group G, control the order of job, read and sort events. Use `settle_all`
when a test checks inactive tabs. Use separate devices for the link tests.

### Gitea access and merge procedure

Use `curl` with the API base `https://git.hemmalab.se/api/v1/repos/scuttle/tuifile`.
Use the header `Authorization: token <token>`. Never print a token.

| Task | API path | Environment variable |
|---|---|---|
| List open PRs | `GET /pulls?state=open` | `GITEA_REPO_RW_TOKEN` |
| Read a PR | `GET /pulls/{n}` | `GITEA_REPO_RW_TOKEN` |
| Read or post a PR comment | `GET` or `POST /issues/{n}/comments` | `GITEA_ISSUES_TOKEN` |
| Read or update an issue | `GET` or `PATCH /issues/{n}` | `GITEA_ISSUES_TOKEN` |
| Merge an approved PR | `POST /pulls/{n}/merge` | `GITEA_REPO_RW_TOKEN` |

Only after the user requests a merge:

1. Check that the PR is open and targets `main`. Compare its head with the approved hash.
2. If the head changed, review the new commits first.
3. Ask Gitea to delete the feature branch after a successful merge. Use `{"do":"merge","head_commit_id":"<approved full hash>","delete_branch_after_merge":true}`.
4. Never push the PR branch directly to `main`. Do not change repository settings.
5. Verify `merged`, `merge_commit_sha` and the state of each fixed issue. Close only verified fixes that remain open.
6. Run `git fetch --prune origin`. Update local `main` with `git merge --ff-only origin/main`.
7. Verify that Gitea removed the feature branch. If it remains, check its tip for new commits before deletion.
8. Remove the local feature branch with `git branch -d <branch>` only when `main` contains all its commits.
9. Update the handoff and status. Follow `AGENTS.md` and `docs/RELEASE.md` for checks, the GitHub copy and the release.

## Instructions for the implementation agent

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

### Open the PR

Push the work branch with `git push -u origin HEAD`. Then open the PR
with `POST /pulls` and `GITEA_REPO_RW_TOKEN`. Use the JSON fields
`title`, `head`, `base` and `body`. Write the body to a file first, and
make the JSON with `python3 -c 'import json ...'`. If the token has no
write access to the repository, use the AGit procedure:

    git push origin HEAD:refs/for/main/<topic> -o title="<title>" -o description="See body."

Then set the body with `PATCH /issues/{n}` and `GITEA_ISSUES_TOKEN`. A
later push to the same `refs/for/main/<topic>` updates the PR. Push the
work branch too, so that both refer to the same commit.

### Answer a review

The reviewer posts a comment on the PR and makes one Gitea issue for
each new defect. Do these steps for each round:

1. Read the last PR comment and each new issue that it links.
2. Fix only the issues that the user names. Leave the other issues for
   later work. Do not change the earlier fixes.
3. For each issue, write the regression test first. Confirm the failure
   on the old code. Then fix it. Commit each issue alone with `Fixes #N`.
4. Commit the changes from an Opus review with `Refs #N` of the issue
   that the change belongs to. Do not put two issues in one commit.
   Use `git apply --cached` with one hunk to split a file.
5. Ask Opus to review the new commits when they change the copy, move,
   delete or sync code. Give it the commit range and the issues.
6. Make an issue for each problem from the review that you do not fix.
7. Update the handoff on the work branch. Push the work branch and the
   PR reference.
8. Post a PR comment with the new head hash and a table of each issue,
   commit, change and test. Add the Opus verdict and the open risks.
9. Give the user the PR URL and stop for the next review.

### Lessons from groups A to E

- The reviewer tests the edge cases with disposable directories. Test
  the same cases before you open the PR. Examples are a change by
  another program during a question, a retry and a type change. Also
  test a root that is gone and a large plan.
- Check each entry just before its change. Do not check a group of
  entries and then give the group to a recursive engine.
- A test of speed must do the work. A stop at the start of a test does
  not measure the algorithm.
- Do not use a fixed delay to get a new file time. Repeat the change
  until the time changes, with a limit on the number of tries.
- The hook `pre-push` runs all checks. The hook `pre-commit` runs the
  fast checks. A commit or push that a hook refuses does not occur.
  Fix the problem and try again.
- Install the two hooks in each clone. `AGENTS.md` gives the commands.
- Run `cargo test` for the changed crate before each commit. The full
  checks run at the push and take some minutes. Ask the user before a
  command that takes more than one minute.
- Test replaced and changed data, not only missing data. Examples are a
  member that a later member replaces and a changed checksum. Group C
  failed its first review on these cases.
- Make the test data with the real tool when the library cannot make
  it, for example `/usr/bin/zstd` for frames with a checksum.
- Check all state that depends on the data, not only the reported
  state. Group D failed its first review: after a new load, the search
  match kept the offsets of the old text.
- A subagent can fix one issue in its own worktree. Give each subagent
  a different file set. Copy its commits to the work branch with
  `git cherry-pick`. Remove the worktrees after the merge.
- Group E: A read can end after a job but contain only entries from before the job.
  Control the order of events. Check inactive tabs after they become active again.
- Group E failed two reviews on event orders. Before you open the PR,
  test each order. Test the first batch, the last batch, `DirDone` and
  the tab change.
- The test helper `settle` waits only for active tabs. Use `settle_all`
  in `app.rs` when a test checks an inactive tab.
- Group F failed its first review on a startup order. A file can
  change between the first read and the start of a watch. Test each
  step of the start: the read of the settings, `App::configure` and
  `App::start`.
- Group F: A fix can cause a new defect. Issue 62 came from the fix of
  issue 61. Check the dialogs and messages after each fix.
- Hold an event in a test: receive events until the event arrives, keep
  it, do the next step, then send the event to the app.
- Group I failed its first review on two cases. A failed read of the
  metadata gave no stamp, and the job accepted the source without it.
  The second hard link of a file failed when the user selected the two
  links as separate sources. Treat a failed read as an error. Test
  hard links in one tree and in separate sources.
- Start a test edit at a known event, for example when a file is gone.
  Do not count progress reports.
- Group L failed two reviews on the mount table. The sequence of the
  lines is not the sequence of the mounts, and the table can change
  during the check. When the check cannot prove that two roots are
  separate, refuse the job. Test a moved mount, a mount during the
  check and a kernel without `STATX_MNT_ID`.
- A test that passes on the old code does not prove a fix. Put the
  defect back for a short time and show that the test fails. Post the
  evidence on the issue.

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
| Medium | [#51](https://git.hemmalab.se/scuttle/tuifile/issues/51) Clear stale matches after F8. | Find `ABCDEFGH` in `éééé12345678ABCDEFGH` at eight columns. Select Windows-1252. Check that `12345678` has no highlight. Check both search directions. |

## E. Jobs and panel state

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Medium | [#12](https://git.hemmalab.se/scuttle/tuifile/issues/12) Count a destination symlink against the target device. | Set `jobs_per_device = 1`. Check that a direct path and a link from another disk share one slot. Check that separate devices can still run jobs concurrently. |
| Medium | [#22](https://git.hemmalab.se/scuttle/tuifile/issues/22) Apply job completion to the original tab. | Switch tabs, swap panels or close the source tab before completion. Check that unrelated marks and cursors stay intact. |
| Medium | [#19](https://git.hemmalab.se/scuttle/tuifile/issues/19) Preserve selection across a pending sort. | Deliver `DirDone` before and after the last sort result. Select a file in the last batch. |
| Medium | [#20](https://git.hemmalab.se/scuttle/tuifile/issues/20) Preserve marks across a filtered refresh. | Refresh with one mark hidden by a filter. Clear the filter and check both marks. |

The [final review of PR 54](https://git.hemmalab.se/scuttle/tuifile/pulls/54#issuecomment-2078)
also covers issues 55, 57 and 58. Group G fixed issues 52, 53 and 56.

## F. Saved settings and startup

| Priority | Issue and scope | Required evidence |
|---|---|---|
| High | [#23](https://git.hemmalab.se/scuttle/tuifile/issues/23) Save a session with a non-UTF-8 tab path. | Save and load an invalid UTF-8 path, an ordinary tab and a hotlist change together. Compare path bytes. Load a state file from the previous version. |
| Medium | [#11](https://git.hemmalab.se/scuttle/tuifile/issues/11) Preserve literal `%` characters in saved remote paths. | Save and parse `report%20final`, `report final` and `100%`. Check that each path retains its exact name. |
| Medium | [#24](https://git.hemmalab.se/scuttle/tuifile/issues/24) Apply `-P` without paths. | Test both panel choices against the opposite saved choice. Keep both saved directories. |
| Medium | [#25](https://git.hemmalab.se/scuttle/tuifile/issues/25) Start config reload on the first run. | Start with an empty config root. Create the config directory and file. Check the first theme and a later edit without a restart. |

The [final review of PR 60](https://git.hemmalab.se/scuttle/tuifile/pulls/60#issuecomment-2174)
also covers issue 61. The first config file can appear between the initial read and the start of the watch.
Group H fixed issues 59 and 62.

## G. Follow-ups from group E

The [second review of PR 63](https://git.hemmalab.se/scuttle/tuifile/pulls/63#issuecomment-2232) confirmed the fix for issue 64.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Medium | [#56](https://git.hemmalab.se/scuttle/tuifile/issues/56) Keep a navigation in another tab at job completion. | Navigate a tab into a subdirectory. Send the job completion before the first batch. Check the new directory. |
| Low | [#53](https://git.hemmalab.se/scuttle/tuifile/issues/53) Remove a selection request when the tab drops a sort. | Send a stale sort result after the end of the read. Move the cursor. Check that a later sort does not move it. |
| Low | [#52](https://git.hemmalab.se/scuttle/tuifile/issues/52) Use the device of the parent for a file destination that is a link. | Split, Combine and Pack to a link. VfsDelete and VfsRename of a local link. |
| Medium | [#64](https://git.hemmalab.se/scuttle/tuifile/issues/64) Keep a cursor move during a refresh. | After `DirDone`, deliver a stale sort. Move the cursor. Check the selection after the valid sort. |

## H. Follow-ups from group F

The [second review of PR 65](https://git.hemmalab.se/scuttle/tuifile/pulls/65#issuecomment-2313) confirmed the fix for issue 66.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Medium | [#59](https://git.hemmalab.se/scuttle/tuifile/issues/59) Open connections that old versions saved with raw paths. | Use old entries with `report final` and `100%`. Check that each opens the exact path. Save the same directory again. Check that the list has one entry. |
| Low | [#62](https://git.hemmalab.se/scuttle/tuifile/issues/62) Show one dialog for an unchanged invalid config at the start. | Write `theme = [` before the start. Check one dialog after the first `ConfigLoaded`. Change the file to a different error. Check a new dialog. |
| Medium | [#66](https://git.hemmalab.se/scuttle/tuifile/issues/66) Decode percent codes after `@` in a path. | Compare Quick connect and the saved connection for `sftp://u@h/team@work/report%20final`. Save the connection. Open it again. Check for `/team@work/report final`. |

## I. Remote transfers

The [second review of PR 68](https://git.hemmalab.se/scuttle/tuifile/pulls/68#issuecomment-2396)
confirmed the fixes for issues 70 and 69.

Use a fake remote VFS or a disposable test server. Check the exact
remote path in `JobSpec::Upload` and on the server.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| High | [#29](https://git.hemmalab.se/scuttle/tuifile/issues/29) Keep spaces in the upload destination. | Test copy and move to `out ` and ` out` next to `out`. Check the path in `JobSpec::Upload` and the directory that receives the file. |
| High | [#26](https://git.hemmalab.se/scuttle/tuifile/issues/26) Keep source edits during a move to a remote VFS. | Append to the same inode after the upload and before the removal. Check that the source stays and the job reports an error. Check that an unchanged source still moves. Use the `Stamp` of the fix for #13. |
| High | [#70](https://git.hemmalab.se/scuttle/tuifile/issues/70) Refuse removal without a stamp. | Force a metadata error. Check that a selected file and a child keep edits after an upload without a stamp. |
| Medium | [#69](https://git.hemmalab.se/scuttle/tuifile/issues/69) Move hard links across separate source trees. | Select two files, then two directories. Check both copies and removals. Repeat with an edit after the first removal. |

## J. Synchronization follow-ups

The [second review of PR 76](https://git.hemmalab.se/scuttle/tuifile/pulls/76#issuecomment-2513)
confirmed the fixes for issues 77, 78 and 79. The tests covered non-UTF-8
mount names, the skip count for filtered entries and the depth of the directory read.

Check the plan before the job and the files after the job. Use
disposable directories. Ask Opus to review each change to the sync job.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Medium | [#44](https://git.hemmalab.se/scuttle/tuifile/issues/44) Check the roots in the sync job. | Give `run_sync` a search root and a stash root. Give it a remote root that is gone and a remote root that is a file. Check that no change occurs. |
| Low | [#32](https://git.hemmalab.se/scuttle/tuifile/issues/32) Normalize `.` and `..` in remote roots. | Test `/t/a/..` against `/t` with a remote VFS. Keep separate sibling roots valid. |
| High | [#41](https://git.hemmalab.se/scuttle/tuifile/issues/41) Detect overlapping local roots through a bind mount. | Compare directory identities (device and inode). Test a source alias of a target descendant. If a bind mount needs root, use a symlink test and document the limit. |
| Medium | [#31](https://git.hemmalab.se/scuttle/tuifile/issues/31) Do not delete entries that the preview did not show. | Preview without Subdirectories. Add a file below a directory with a delete. Run the job. The file must stay, or the job must ask. |
| Medium | [#40](https://git.hemmalab.se/scuttle/tuifile/issues/40) Ask one time for each changed path. | Delete a parent and its child on the same side. Edit the child after the preview. Select Skip. Check one question and that the child stays. |
| Medium | [#39](https://git.hemmalab.se/scuttle/tuifile/issues/39) Show a pending directory delete under the Delete filter. | Set Delete on an equal directory. Hide equal rows. Check that the Delete filter shows the row and the cleared child copy. |

## K. Follow-ups from group I

The [second review of PR 82](https://git.hemmalab.se/scuttle/tuifile/pulls/82#issuecomment-2572)
confirmed the fix for issue 83 with the test server in `crates/tuifile-core/src/ops/upload.rs`.
Group M fixed two issues: [progress after a failed rename](https://git.hemmalab.se/scuttle/tuifile/issues/81)
and [a test that can pass without an upload](https://git.hemmalab.se/scuttle/tuifile/issues/84).

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Medium | [#71](https://git.hemmalab.se/scuttle/tuifile/issues/71) Skip a child that disappears during the scan. | Remove a child between `read_dir` and the read of its metadata. Check that the other entries move. Check that other read errors still stop the tree. |
| Medium | [#67](https://git.hemmalab.se/scuttle/tuifile/issues/67) Let a Retry upload a changed source. | Change a source during the upload. Select Retry. Check that the server has the new content. Check that the removal uses the stamp of the uploaded content. |
| High | [#83](https://git.hemmalab.se/scuttle/tuifile/issues/83) Keep the permissions of a replacement file. | Replace a file with another file of the same size during Retry and the initial scan. Check the bytes, mode, time and source removal. |

## L. Follow-ups from group J

The [third review of PR 87](https://git.hemmalab.se/scuttle/tuifile/pulls/87#issuecomment-2659)
confirmed the fixes for a moved mount (88) and a mount change during the check (89).
The test also passed without mount IDs (90).
Group N has issues 85 and 86.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Low | [#74](https://git.hemmalab.se/scuttle/tuifile/issues/74) Check an archive root before the copies. | Remove the archive file after the preview. Check that the job stops before the first change. |
| Low | [#73](https://git.hemmalab.se/scuttle/tuifile/issues/73) Apply the bind mount check to archive roots. | Put the archive in a bind mount alias of the other root. Check a stop and an unchanged tree. |
| Low | [#72](https://git.hemmalab.se/scuttle/tuifile/issues/72) Ignore a mount that a later mount hides. | Mount A at `/x/y`, then B at `/x`. Check that the key of `/x/y` uses B. Test with the parser and with `unshare -rm`. |
| Low | [#80](https://git.hemmalab.se/scuttle/tuifile/issues/80) Show a read error of a directory without preview entries. | Remove the read permission. Check the error question with Retry, Skip and Stop, and that the directory stays. |
| Low | [#75](https://git.hemmalab.se/scuttle/tuifile/issues/75) Make `bind_replaces_old_socket` reliable. | Find the cause. Run the full library tests ten times. Ask the user before a run that takes more than one minute. |

## M. Follow-ups from group K

The [review of PR 91](https://git.hemmalab.se/scuttle/tuifile/pulls/91#issuecomment-2694)
confirmed both fixes and tested Skip and Stop at a late conflict.
[Issue 92](https://git.hemmalab.se/scuttle/tuifile/issues/92) remains open for a separate PR.
When the source grows, check each progress report against the total in that report.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Low | [#84](https://git.hemmalab.se/scuttle/tuifile/issues/84) Make the test of issue 83 strict. | Require one error, a complete move, the replacement bytes, mode `0600` and no source. Check that a skipped Retry fails the test. |
| Low | [#81](https://git.hemmalab.se/scuttle/tuifile/issues/81) Count the bytes of a file one time after a failed rename. | Make the rename fail. Select Retry, then Skip. Check that `bytes_done` is not more than `bytes_total`. |

Issue 84 changes only a test. Thus its commit has no failing test
before the fix. Instead, show that the new test fails when the job
skips the Retry.

## N. Follow-ups from group L

Ask Opus to review the changes to the sync job.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Low | [#85](https://git.hemmalab.se/scuttle/tuifile/issues/85) Do not count a gone directory as a skip. | Remove a deleted directory without preview entries after the preview. Check that the report has no skip. |
| Low | [#86](https://git.hemmalab.se/scuttle/tuifile/issues/86) Let `Server::bind` get a socket that a short process holds. | Give a copy of the old socket to a short process. Check that `Server::bind` gets the socket after the process stops. Do not replace an active instance. |
| Medium | [#95](https://git.hemmalab.se/scuttle/tuifile/issues/95) Limit the wait for a full socket queue. | Check that `Server::bind` returns `Ok(None)` after about three seconds. Check that the socket stays. |

## O. Follow-up from group M

Ask Opus to review the changes to the move code.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Low | [#92](https://git.hemmalab.se/scuttle/tuifile/issues/92) Keep the progress within the total when the source grows during a read. | Make the source longer during the read. Test Retry and Skip separately. Check each report with a known positive total for `bytes_done <= bytes_total`. |

## P. Follow-up from group N

Do this group after Gitea merges group O. Ask Opus to review the
changes to the sync job.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Low | [#93](https://git.hemmalab.se/scuttle/tuifile/issues/93) Count a directory that stays in `remove_empty_dir` as a skip. | Add an entry after the check of `delete_dir` and before the remove. Check that the report has one skip and that the directory stays. |

## Q. Follow-ups from PR 97

Ask Opus to review the changes to the sync job.

| Priority | Issue and scope | Required evidence |
|---|---|---|
| Medium | [#100](https://git.hemmalab.se/scuttle/tuifile/issues/100) Check the approved directory again on Retry. | Replace the directory during the error question. Check one changed-entry question. Skip keeps the replacement. |
| Medium | [#101](https://git.hemmalab.se/scuttle/tuifile/issues/101) Do not find "not found" in an echoed path. | Use the real `map_error` with a denied directory named `not found`. Check one error and one skip. Check a real missing directory. |
| Low | [#99](https://git.hemmalab.se/scuttle/tuifile/issues/99) Select a rule for the ambiguous 550 reply of vsftpd. | Give the reply for a missing directory. Check Skip and Retry against the rule. |
| High | [#102](https://git.hemmalab.se/scuttle/tuifile/issues/102) Check each directory of a tree delete before its remove. | Replace a child during its error question. Replace a parent during the question of a later file. Skip keeps each replacement. |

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
