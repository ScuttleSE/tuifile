# Handoff 0086: Implementation of the review groups

## Goal

Prepare a new implementation agent for review groups C to F.

## Commits

- `docs: Add the implementation procedure for the review groups` (this handoff)

## State

Gitea merged group A (PR 27) and group B (PR 33). The fixes close
issues 13, 14, 15, 16, 17, 18, 21, 28, 30, 34 to 38, 42 and 43.
`docs/REVIEW-22.md` has the procedure for the implementation agent, the
procedure to open a PR and the procedure to answer a review.

## Open problems

- Groups C, D, E and F are not started.
- Issues 26 and 29 cover remote transfers.
- Issues 31, 32, 39, 40, 41 and 44 cover limits of the sync.
- UAT 18 is pending.

## Next step

Start group C on `fix/review-22-archives` from the latest `origin/main`.
Fix issue 6, then issue 10. Use "Instructions for the implementation
agent" in `docs/REVIEW-22.md`. Open one PR. Give the user the PR URL and
stop. Do not start group D before the user merges group C.

## Files to read

- `docs/REVIEW-22.md`: The groups, the procedures and the group C tests.
- `docs/PLAN.md`: The rules for archives and the integrity of files.
- `crates/tuifile-core/src/archive/tar.rs`: TAR members and hard links.
- `crates/tuifile-core/src/archive/mod.rs`: Compressed streams.
- `crates/tuifile-core/src/archive/single.rs`: Single file extraction.
- `crates/tuifile-core/src/ops/extract.rs`: The destination of an extraction.
