# Handoff 0051: milestone 11, UAT 11

## Goal

Do the steps 11.2 to 11.6 of milestone 11. Prepare UAT 11.

## Commits

- `4852f9e` ui: Replace control characters in names on the screen
- `b495164` security: Protect the socket, temporary files and logs
- `62407bf` security: Harden the archive readers and the viewer loaders
- `178b350` ops: Check the inode before a move removes a source
- `de62dcf` checks: Add cargo deny for advisories and licenses
- `f8045f2` remote: Refuse a move onto the same file and close connections
- `2ca099a` xtask: Add audit test data to demo-dir
- The commit of this handoff: docs: Write UAT 11 and handoff 0051

## State

- All 23 rows of `docs/audit.md` have the state Safe, Fixed or
  Accepted. The notes of each step tell the details.
- Two data-loss bugs are fixed:
  - A move that copies removed a source that another program replaced
    during the move. Now the move compares the inode first.
  - A move between two connections to the same server removed the
    source after the copy wrote onto the same file.
- Opus reviewed the changes of steps 11.4, 11.5 and 11.6 to the copy,
  move, extract and upload code.
- `cargo deny check` is in the hook. Five advisories have no fixed
  version. `deny.toml` tells why the program can ignore them.
- `cargo xtask demo-dir` makes the directory `audit` for UAT 11.

## Open problems

- RUSTSEC-2023-0071: the `rsa` crate has a timing leak. It affects only
  the signature with the local RSA key of the user. No fixed version is
  available.
- A memory map of a text file can cause SIGBUS when another program
  makes the file shorter. This applies only to `tuifile-view`.
- A move cannot find the same remote file through two host names or
  through an FTP chroot.
- FTPS supports only explicit TLS. Implicit TLS on port 990 is not
  available.
- The program cannot remove an entry by inode. A short time between the
  check and the removal stays.

## Next step

UAT 11. The user does the tests in `docs/uat/11-audit.md`. Write each
problem as a task in the section "Changes from this UAT". Fix each
problem in a separate commit. When the user approves, set the result
to "Approved" and set milestone 11 to "Complete" in `docs/STATUS.md`.

## Files to read

- `docs/uat/11-audit.md`: the tests.
- `docs/audit.md`: the rows, the states and the notes.
