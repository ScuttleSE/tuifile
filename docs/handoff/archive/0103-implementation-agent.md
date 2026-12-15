# Handoff 0103: Implementation of review groups J and K

## Goal

Prepare a new implementation agent for the last open issues of
milestone 22.

## Commits

- `c934475`: Gitea merged [PR 68](https://git.hemmalab.se/scuttle/tuifile/pulls/68) (group I).
- `5396433` docs: Prepare the reviewer handoff after PR #68
- This handoff.

## State

Groups A to I are complete. Gitea has no open PR. Milestone 22 has eight
open issues in two groups:

- Group J, synchronization: issues 44, 32, 41, 31, 40 and 39 on
  `fix/review-22-sync`.
- Group K, follow-ups from group I: issues 71 and 67 on
  `fix/review-22-upload`. The Opus reviews of group I found them.

`docs/REVIEW-22.md` gives the order and the required evidence of each
issue. The reviewer reads `docs/handoff/archive/0102-reviewer.md`.

## Open problems

- Issues 31, 32 and 44 have no labels. Add area, priority and kind
  labels when you start group J.
- Issue 41 can need a bind mount. A bind mount needs root. Test the
  identity check with another method if root is not available.
- A stamp does not detect an overwrite with the same size in one clock
  tick. No fix is possible.
- UAT 18 is pending.

## Next step

Act as the implementation agent for group J on `fix/review-22-sync`.

1. Create the branch from the latest `origin/main`.
2. Fix the issues in the order of the group J table in `docs/REVIEW-22.md`.
3. Write one commit and one regression test for each issue. Confirm that each test fails before the fix.
4. Ask Opus to review the changes, because they change the sync job.
5. Record the work in this handoff on the work branch. Open one PR.
6. Give the user the PR URL and stop.

Answer each review with "Answer a review" in `docs/REVIEW-22.md`. Start
group K only after Gitea merges group J. Use the same steps for group
K on `fix/review-22-upload`.

## Files to read

- `docs/REVIEW-22.md`: The procedures, the lessons and the tables of groups J and K.
- `docs/PLAN.md`: Integrity of files, remote file systems and synchronization.
- `crates/tuifile-core/src/sync.rs` and `crates/tuifile-core/src/ops/sync.rs`: The sync plan and the sync job (group J).
- `crates/tuifile-core/src/ops/upload.rs`: The scan, `check_stamp` and the removal (group K).
- `crates/tuifile-core/src/ops/remove.rs`: `Stamp`, `Unlinked` and `remove_rel` (group K).

## Result of group J

The implementation agent did group J on `fix/review-22-sync`:

| Issue | Commit | Regression test |
|---|---|---|
| 44 | `sync: Check search, stash and remote roots in the job` | `search_and_stash_roots_are_refused`, `remote_root_that_is_not_a_directory_stops_the_job` |
| 32 | `sync: Normalize remote roots in the overlap check` | `remote_roots_overlap_after_normalization` |
| 41 | `sync: Detect overlapping local roots through a bind mount` | `bind_mount_alias_of_a_root_is_refused`, `mount_table_gives_the_path_in_the_file_system` |
| 31 | `sync: Keep entries below a directory that the preview did not show` and a follow-up from the Opus review | `directory_delete_without_subdirectories_keeps_unseen_entries` |
| 40 | `sync: Ask one time for a child of a deleted directory` | `parent_and_child_deletes_ask_one_time` |
| 39 | `syncview: Show a delete of an equal row under the Delete filter` | `delete_of_an_equal_directory_shows_under_the_delete_filter`, `sync_delete_tells_the_number_of_cleared_copies` |

Each test failed before its fix. The bind mount test uses `unshare -rm`.
Without `unshare`, it does nothing. The Opus review approved the
changes. It found issues 72, 73 and 74. They are open in milestone 22.
The next step is the review of the PR. Group K starts after the merge.

## Review round 1 of PR 76

The independent review found issues 77, 78 and 79. The user selected
all three. Each fix has its own commit and test:

| Issue | Commit | Regression test |
|---|---|---|
| 77 | `sync: Read the mount table as bytes in the overlap check` and a follow-up from the Opus review | `bind_mount_alias_of_a_root_is_refused` with a mount name that has the byte `0xff`, `mount_table_with_bytes_that_are_not_utf8` |
| 78 | `sync: Count a kept flat directory with a filtered child as a skip` | `flat_directory_delete_counts_a_filtered_child` |
| 79 | `sync: Do not walk below a directory without preview entries` | `flat_directory_delete_reads_only_the_first_level` |

The Opus review found issue 80. It is open. Without the mount table,
the job refuses a local sync.
