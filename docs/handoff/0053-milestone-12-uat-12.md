# Handoff 0053: milestone 12, UAT 12

## Goal

Add releases on Gitea. Make the first release `v0.1.0`. Prepare UAT 12.

## Commits

- `5b7039b` docs: Add milestone 12 for releases
- `8fe0f31` xtask: Add the release command
- `fa6410e` xtask: Add the push command with a release
- The commit of this handoff: docs: Write UAT 12 and handoff 0053

## State

- `cargo xtask release` makes a release. `cargo xtask push` pushes and
  then makes a release when code changed. `docs/RELEASE.md` tells the
  procedure.
- The version is `0.1.N`. N is the number of commits after the tag
  `v0.1.0`.
- The release `v0.1.0` is on Gitea. The agent downloaded it. The
  checksum and `--version` are correct.
- The token is in `~/.config/tuifile/release-token` with mode 0600.

## Open problems

- The release is only for x86_64 Linux with glibc.
- The tests do not use a Gitea server. The first release was the first
  test of the upload.

## Next step

UAT 12. The user does the tests in `docs/uat/12-releases.md`. Write each
problem as a task in the section "Changes from this UAT". When the user
approves, set the result to "Approved" and set milestone 12 to
"Complete" in `docs/STATUS.md`.

## Files to read

- `docs/uat/12-releases.md`: the tests.
- `docs/RELEASE.md`: the release procedure.
