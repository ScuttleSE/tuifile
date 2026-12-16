# Handoff 0119: Merge group Q

## Goal

Merge PR 103 after the independent review. Check the procedure for release 0.2.0.

## Commits

- `3ce78e5`: The reviewer approved this commit.
- `c8e6ee9`: Gitea merged PR 103 into `main`.

## State

The [reviewer](https://git.hemmalab.se/scuttle/tuifile/pulls/103#issuecomment-2875) verified all six corrections.
The workspace had 1,068 passing tests and two ignored tests. The other checks passed.
The merged files match the approved commit. Gitea closed issues 99 through 102.
No issue or PR remained open after the merge.

## Open problems

- A directory can change during a series of removes without a question. See `docs/PLAN.md`.
- UAT 18 remains open.

## Next step

Prepare release 0.2.0 before the next push. The push can start a release automatically.
Set the workspace version to `0.2.0` in `Cargo.toml`. Update `Cargo.lock`.
Commit both files together. Ask before long commands.
Use `cargo xtask push` on `main`. The command makes the base tag.
Check both releases and their checksums.

## Files to read

- `docs/RELEASE.md`: Version numbers, publication and recovery.
- `xtask/src/push.rs`: The conditions for an automatic release.
- `xtask/src/version_calc.rs`: The base tag and the patch number.
