# Handoff 0048: milestone 10, UAT 10

## Goal

Complete step 10.5 and prepare UAT 10.

## Commits

- `24e62a0` remote: Add the FTP and FTPS VFS and the demo server
- The commit of this handoff: docs: Write UAT 10 and handoff 0048

## State

- `crates/tuifile-core/src/remote/ftp.rs` has the FTP and FTPS VFS. It
  keeps a pool of a maximum of 8 connections.
- The FTP test server uses `libunftp`. Only the feature `test-server`
  and the tests use it.
- `cargo xtask demo-server <dir>` starts SFTP on port 2222 and FTP on
  port 2121. The user is `test` and the password is `test`.
- All steps of milestone 10 are complete. UAT 10 is ready in
  `docs/uat/10-sftp-ftp.md`.

## Open problems

- FTPS has no test.
- The LIST format of FTP has only unit tests.
- An FTP upload checks the name and then sends `STOR`. This is not
  atomic.
- The open problems of handoffs 0045 to 0047.

## Next step

The user does UAT 10. Write each problem as a task in the section
"Changes from this UAT". Fix the problems. When the user approves,
milestone 10 is complete.

## Files to read

- `docs/uat/10-sftp-ftp.md`
- `docs/PLAN.md`: the section "Remote file systems".
