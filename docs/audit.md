# Audit of known bugs and CVEs

This document lists the known critical bugs and CVEs of Midnight
Commander (MC) and Double Commander (DC). Each row gives a class of
problem, the area of tuifile and the check. Milestone 11 does the
checks. The step column gives the step that does the check.

## States

| State | Meaning |
|---|---|
| Open | Nobody did the check. |
| Safe | The check passed. A test shows it. |
| Fixed | The check failed. A commit fixed the problem. A test shows it. |
| Accepted | The problem stays. The row tells why. |

## Sources

- MC: the Debian security tracker, <https://security-tracker.debian.org/tracker/source-package/mc>.
- MC: the list of the user from <https://www.cvedetails.com>. It gives
  20 CVEs from 1999 to 2005.
- DC: the issues at <https://github.com/doublecmd/doublecmd/issues> and
  the Mantis tracker at <https://doublecmd.sourceforge.io/mantisbt/>.

## Problems

| No. | Origin | Class | Area of tuifile | Check | Step | State |
|---|---|---|---|---|---|---|
| A1 | General | Control characters and escape sequences in names change the terminal. | The panels, the status bar, the dialogs, the find results, the tab bar and the viewer list. | Replace each control character in a name before the program draws it. | 11.2 | Fixed |
| A2 | MC CVE-2000-1109, CVE-2004-1175, CVE-2012-4463 | A name with shell characters runs a command. | `tuifile/src/external.rs`, the associations, the previewers in `tuifile-view/src/load/tool.rs`. | Give each name as one argument. Do not put a name in a shell command. Test names with `;`, `$()`, quotes, a newline and a leading `-`. | 11.3 | Fixed |
| A3 | MC CVE-2004-0231, DC #2022 | A temporary file has a name that other users can know. | The extract to a temporary directory, the viewer, the pack job. | Make each temporary directory with a random name and mode 0700. Open each temporary file with `O_EXCL`. | 11.3 | Fixed |
| A4 | General | Other users can connect to the IPC socket. | `tuifile-core/src/ipc.rs`, `tuifile/src/view_link.rs`. | Put the socket in a directory with mode 0700, or set mode 0600 on the socket. | 11.3 | Fixed |
| A5 | MC extfs, DC Mantis 475 | An archive entry writes outside the target directory with `..`, an absolute path or a symbolic link. | `tuifile-core/src/archive/`, `ops/extract.rs`. | Refuse each entry that goes outside the target. Do not follow a link from the archive during the extract. | 11.4 | Open |
| A6 | MC CVE-2003-1023, CVE-2004-0226, CVE-2004-0232, CVE-2004-1004, CVE-2004-1005, CVE-2004-1009, CVE-2004-1090 to CVE-2004-1176, CVE-2005-0763 | A bad archive causes a crash, an infinite loop or a large use of memory. | The archive readers and the parsers of `7z` and `bsdtar` output. | Return an error for bad input. Limit the depth of links and the size of the index. Test with bad archives. | 11.4 | Open |
| A7 | DC Mantis 1987 | An operation in an archive changes all entries with the same base name. | The archive index. | Find entries by the full path only. | 11.4 | Open |
| A8 | DC Mantis 311, 522 | A copy puts a directory into itself. | `tuifile-core/src/ops/plan.rs`. | Compare the resolved paths. Refuse a target in the source. | 11.5 | Open |
| A9 | MC, DC | A copy or a move of a file onto the same file deletes the data. The same file can have two names through a link. | The copy engine and the move. | Compare the device and the inode. Refuse the operation. | 11.5 | Open |
| A10 | MC, DC #2131, #1964 | A move removes the source before the copy is complete. A copy does not find a short write. | The copy engine, the extract job, the upload job. | Remove a source only after `fsync` and the check. Test with a failed write. | 11.5 | Open |
| A11 | DC #2324, #1930 | A recursive delete or copy follows a link to a directory. | `ops/remove.rs`, `ops/copy.rs`. | Do not follow links in a recursive operation. Delete the link only. | 11.5 | Open |
| A12 | DC #1786 | The conflict rule does not apply to files in a merged directory. | The conflict dialog and the plan. | Apply the rule to each file. | 11.5 | Open |
| A13 | DC #2770, Mantis 2257 | Trash fails and the program deletes the file permanently. | `ops/trash.rs`. | Show an error. Ask the user before a permanent delete. | 11.5 | Open |
| A14 | DC Mantis 357 | A rename loses the file. A rename that changes only the case of the name fails. | Shift+F6, the multi-rename job. | Use `renameat2` with `NOREPLACE`. Test a rename that changes only the case. | 11.5 | Open |
| A15 | DC #3174 | A batch operation uses the index of a list. The list changes and the operation uses a different file. | The marks, the directory compare, the watcher. | Keep the name of each entry in a job, not the index. | 11.5 | Open |
| A16 | MC CVE-2021-36370 | The SFTP client does not check the host key. | `tuifile-core/src/remote/sftp.rs`. | Refuse a changed host key. Ask the user for a new host. Test both cases. | 11.6 | Open |
| A17 | General | The FTPS client does not check the certificate. | `tuifile-core/src/remote/ftp.rs`. | Check the certificate and the host name. Add a test for FTPS. | 11.6 | Open |
| A18 | Handoff 0049 | An FTP upload is not atomic. Two connections show the same file. | `remote/ftp.rs`, the move. | Write to a temporary name, then rename. Find the same server in a move. | 11.6 | Open |
| A19 | DC #1303, BSVD-2025-001 | A crate or a library has a known CVE. A program loads a library from a path that other users can write. | `Cargo.lock`, the external tools. | Add `cargo audit` or `cargo deny` to the checks. Find each external tool with `PATH` only. | 11.6 | Open |
| A20 | MC CVE-2023-45925 | An optional part, for example the clipboard, causes a crash. | `tuifile/src/clipboard`, the viewer start. | Show an error when the part is not available. | 11.6 | Open |
| A21 | MC CVE-1999-1337 | Other users can read the user names, the passwords and the history in a file. | The state file, the config, the hotlist, the history, the log file and `known_hosts`. | Do not write a password to a file. Write each file with mode 0600. | 11.3 | Fixed |
| A22 | MC CVE-1999-0480, CVE-2000-1108 | Another user puts a link at a path. The program writes through the link to a different file. | The state file, the config, the log file, the temporary files and the socket. | Do not follow a link at the final path when the program makes a file. Test with a link at each path. | 11.3 | Fixed |
| A23 | MC CVE-2001-1429 | A bad file causes a crash of the viewer or the editor. | `tuifile-view/src/load/`, the terminal viewer. | Return an error for bad input. Do not stop the program. Test with bad files of each type. | 11.4 | Open |

## Notes on step 11.3

- A2: Each command line is an argument list. No code puts a name in a
  shell string. The program adds `./` to a relative name that starts
  with `-`. The command line that the user types runs as typed.
- A3: The root of the temporary files has the process ID in its name.
  The program checks that the directory belongs to the user and has mode
  0700. Each open uses a new random directory in it.
- A21: The config does not keep passwords. The URL parser refuses a
  password. No log line has a password.
- A22: Accepted: `known_hosts` can be a link. The directory `~/.ssh` of
  the user holds it, as for OpenSSH. The program makes the file with
  mode 0600.
- A22: Accepted: the user can start the program with a link as the
  config file or state file. The rename replaces the link. It does not
  write through the link.
