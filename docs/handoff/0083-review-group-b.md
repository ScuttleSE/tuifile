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

## State

The branch `fix/review-22-sync` has the three fixes. Each fix has a
regression test. Each test failed before its fix. All checks pass.

The Opus model reviewed the group. The result was "approve with
notes". The commits `583b33a` and `7511243` do the changes from the
review.

## Open problems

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
