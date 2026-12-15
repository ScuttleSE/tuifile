# Handoff 0087: Review group C, archive extraction

## Goal

Fix issues 6 and 10 of review group C on `fix/review-22-archives`.
Open one PR for the independent review.

## Commits

- `0e2397e` archive: Extract TAR hard links with their content
- `3394c14` archive: Read all frames of a Zstandard stream
- This handoff.

## State

A TAR hard link gets the content of the earlier member that it refers
to. The listing shows the size of that member. A link without a target
causes an error. The Zstandard reader decodes all frames and skips
skippable frames. An incomplete frame causes an error. The tests are in
`crates/tuifile-core/tests/extract.rs`. All checks pass.

## Open problems

- The fixes do not change the copy engine or the job queue. Thus no
  Opus review was necessary.
- UAT 18 is pending.

## Next step

The independent reviewer reviews the PR of group C. Use "Instructions
for the independent reviewer" in `docs/REVIEW-22.md`. After the user
merges the PR, start group D on `fix/review-22-viewer`.

## Files to read

- `docs/REVIEW-22.md`: The groups, the procedures and the group C tests.
- `crates/tuifile-core/src/archive/tar.rs`: The hard link resolution.
- `crates/tuifile-core/src/archive/mod.rs`: The reader `ZstFrames`.
- `crates/tuifile-core/tests/extract.rs`: The regression tests.
