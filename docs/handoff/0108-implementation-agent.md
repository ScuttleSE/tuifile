# Handoff 0108: Group L on fix/review-22-sync-2

## Goal

Fix the issues of group L: 74, 73, 72, 80 and 75. Open one PR.

## Commits

- `a52ba48` sync: Test an archive root that is gone after the preview (#74)
- `20c4c6c` sync: Test the bind mount check with archive roots (#73)
- `2f84f20` sync: Ignore a mount that a later mount hides (#72)
- `8e0a3a9` sync: Show a read error of a directory without preview entries (#80)
- `30ebb3d` test: Make bind_replaces_old_socket reliable (#75)
- `8b523ff` sync: Use the parent of each mount to find the visible mount (Opus review, #72)
- `001505d` sync: Tell the limit of the line order in fs_key (Opus review, #72)
- This handoff.

## State

Each issue has a regression test. Each test fails before its fix.
The tests of issues 74 and 73 passed on `origin/main`: the fix for
issue 43 (`d190501`) already resolves the anchor of an archive root. A
mutation that removes the check makes each test fail. The issues have
comments with this evidence.

Opus reviewed all commits. The first review found that the line order
of the mount table is not the order of the mounts after a move.
`fs_key` now follows the parent of each mount. The second review
approved.

Ten runs of `cargo test -p tuifile-core --lib` passed.

## Open problems

- Issue 85: a flat delete counts a gone directory as a skip.
- Issue 86: `Server::bind` can see a closed socket as active for a short time.
- `fs_key` uses the line order for two children of one mount. A move to a parent of the point of an earlier child gives a wrong key.
- The tests with mounts run only when `unshare -rm` is available.
- UAT 18 is pending.

## Next step

The independent reviewer reviews the PR of group L. Use
`docs/handoff/0106-reviewer.md` and the reviewer instructions in
`docs/REVIEW-22.md`. After Gitea merges group L, an implementation
agent does group M on `fix/review-22-upload-2`.

## Files to read

- `docs/REVIEW-22.md`: The procedures and the tables of groups L and M.
- `crates/tuifile-core/src/ops/sync.rs`: `fs_key`, `check_roots`, `delete_dir`, `is_empty_dir` and their tests.
- `crates/tuifile-core/src/instance.rs`: The test of issue 75.
