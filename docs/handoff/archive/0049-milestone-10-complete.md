# Handoff 0049: milestone 10 complete

## Goal

Record the approval of UAT 10. Milestone 10 is complete.

## Commits

- `24e62a0` remote: Add the FTP and FTPS VFS and the demo server
- The commit of this handoff: docs: Approve UAT 10 and write handoff 0049

## State

- The user approved the tests 1 to 26 of UAT 10. The look and feel is
  OK.
- tuifile opens SFTP, FTP and FTPS connections with Ctrl+F. The user
  can read, copy, move, rename and delete on a remote VFS.
- `cargo xtask demo-server <dir>` starts the test servers.
- Handoffs 0045 to 0048 tell the details of the steps.

## Open problems

- FTPS has no test.
- An FTP upload checks the name and then sends `STOR`. This is not
  atomic.
- Two connections to the same server can show the same file. A move
  with an overwrite can then remove the new file.
- The server resolves links in a remote path.
- Back in the history to a remote location opens the connection again.
- The program does not close the connections when it stops.

## Next step

Start milestone 11. Read the section "Milestones" in `docs/PLAN.md`.
Milestone 11 finds the known critical bugs and CVEs of Midnight
Commander and Double Commander. Write the steps of milestone 11 in
`docs/STATUS.md`. Then do the first step.

## Files to read

- `docs/PLAN.md`: the sections "Milestones", "Integrity of files" and
  "Remote file systems".
- `docs/STATUS.md`: the steps of the previous milestones.
