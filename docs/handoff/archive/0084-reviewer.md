# Handoff 0084: Independent review after group B

## Goal

Merge the approved group B fixes. Prepare the next reviewer for group C.

## Commits

- `818e7f4`: Group A, [PR 27](https://git.hemmalab.se/scuttle/tuifile/pulls/27).
- `6058f07`: The approved head of group B.
- `e909665`: Gitea merge of [PR 33](https://git.hemmalab.se/scuttle/tuifile/pulls/33).
- `docs: Prepare the reviewer handoff after PR #33` (this handoff).

## State

The merge has the same files as the approved head. Gitea closed issues
16, 17, 18, 34, 35, 36, 37, 38, 42 and 43. The workspace tests had
981 passes and one ignored test. The [final review](https://git.hemmalab.se/scuttle/tuifile/pulls/33#issuecomment-1682)
records the independent tests for delete retries and replaced roots.

## Open problems

- Issues 26 and 29 cover remote transfers.
- Issues 31, 32, 39, 40, 41 and 44 cover synchronization limits.
- UAT 18 is pending. The review does not replace the UAT.

## Next step

Act as the independent reviewer. Another agent prepares group C on
`fix/review-22-archives`. No PR was open at this handoff. Check Gitea
for the current PR. Review issues [6](https://git.hemmalab.se/scuttle/tuifile/issues/6)
and [10](https://git.hemmalab.se/scuttle/tuifile/issues/10) against the PR head.
Post the verdict on the PR. Wait for the user to request a merge.

## Files to read

- `docs/REVIEW-22.md`: The reviewer procedure, API tokens and group C tests.
- `docs/PLAN.md`: The archive and file integrity rules.
- `crates/tuifile-core/src/archive/tar.rs`: TAR member selection and hard links.
- `crates/tuifile-core/src/archive/mod.rs`: Compressed streams.
- `crates/tuifile-core/src/archive/single.rs`: Single file extraction.
- `crates/tuifile-core/src/ops/extract.rs`: Destination handling.
