# Handoff 0082: Review group A, local file operations

## Goal

Fix issues 13, 14, 21 and 15 of Gitea milestone 22. Open one pull
request for review.

## Commits

- `fa206c6` ops: Keep a move source that changed after its copy
- `4c2e18a` app: Keep spaces in the destination of F5 and F6
- `0b684f0` app: Keep a non-UTF-8 name when the rename text is unchanged
- `b60a21c` trash: Shorten long names in the trash
- `13462de` ops: Test a source change during a copy
- `241d755` ops: Move all hard links of a file in one job
- `d28aaef` ops: Make the test of a source change independent of the clock
- `8a18cc8` ops: Test an edit after the first unlink of a hard link
- `ee170ff` ops: Accept only stamps that the job changed for hard links
- `818e7f4` ops: Start a new stamp chain after a change during an unlink

## State

The branch `fix/review-22-local` has the four fixes. Each fix has a
regression test. Each test failed before its fix. All checks pass.

The Opus model reviewed the fix for issue 13. The result was "approve
with notes". The commit `13462de` adds the requested test and comments.

The review of pull request 27 found two problems with hard links
(issues 28 and 30). The job now tracks changes that its own removals
make to the file. The reviewer approved `818e7f4` after tests across
two file systems with verification on and off.

## Open problems

- Issue 26: a move to a remote VFS has the same problem as issue 13.
- Issue 29: an upload removes spaces from the destination path.
- An edited rename text for a name that is not UTF-8 loses the bytes
  that are not valid.
- The transfer dialog shows a destination that is not UTF-8 with
  replacement characters.
- UAT 18 is pending.

## Next step

After the merge of pull request 27, start group B on `fix/review-22-sync`.
Use the order in `docs/REVIEW-22.md`.

## Files to read

- `docs/REVIEW-22.md`: The groups, tests and review procedure.
- `crates/tuifile-core/src/ops/sync.rs`: The code of group B.
