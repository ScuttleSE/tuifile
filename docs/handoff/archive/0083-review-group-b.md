# Handoff 0083: Review group B, synchronization

## Goal

Fix issues 16, 18 and 17 of Gitea milestone 22. Open one pull request
for review.

## Commits

- `7f61ac4` sync: Refuse roots where one directory contains the other
- `ee77bce` sync: Prevent a delete of a directory with a copy into it
- `a9f40bc` sync: Keep entries added below a deleted directory after preview
- `583b33a` sync: Keep the preview trees without a copy
- `7511243` sync: Test the delete and copy conflict with the direction Both
- `c4662d1` sync: Check and delete each entry alone (issue 37)
- `bcffa81` sync: Stop the job when a local root is gone (issue 36)
- `47af70c` sync: Keep a directory that replaced a file of the preview (issue 34)
- `6e1fc81` sync: Find preview conflicts without a scan of all rows (issue 35)
- `90161aa` sync: Index directory deletes in the check before the copies (issue 38)
- `c394bc8` docs: Correct the numbers of the sync job rules
- `ad86eef`, `5ac2692`, `0ea8430`, `01f8c59`: changes from the second Opus review
- `1558438` sync: Check a changed entry again after a retry of its delete (issue 42)
- `d190501` sync: Stop the job when a local root is not a directory (issue 43)

## State

The branch `fix/review-22-sync` has the fixes for issues 16, 18 and
17. It also has the fixes for issues 37, 36, 34, 35 and 38 from the
first review of the pull request, and for issues 42 and 43 from the
second review. Each fix has a
regression test. Each test failed before its fix. All checks pass.

The Opus model reviewed the group. The result was "approve with
notes". The commits `583b33a` and `7511243` do the changes from the
review.

## Open problems

- The local delete of a file does not compare a stamp. A change
  between the check and the unlink is possible.
- Issues 39, 40 and 41 are open for later work.

- Issue 31: without subdirectories, a directory delete uses the
  entries of its own walk.
- Issue 32: `roots_overlap` does not resolve `..` for remote roots.
- Issue 26: a move to a remote VFS has the same problem as issue 13.
- UAT 18 is pending.

## Next step

Wait for the review of the pull request for group B. Do not merge it.
After the merge, start group C on `fix/review-22-archives`. Use the
order in `docs/REVIEW-22.md`.

## Files to read

- `docs/REVIEW-22.md`: The groups, tests and review procedure.
- `crates/tuifile-core/src/ops/extract.rs`: The code of group C.
