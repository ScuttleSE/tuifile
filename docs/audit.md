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
| A5 | MC extfs, DC Mantis 475 | An archive entry writes outside the target directory with `..`, an absolute path or a symbolic link. | `tuifile-core/src/archive/`, `ops/extract.rs`. | Refuse each entry that goes outside the target. Do not follow a link from the archive during the extract. | 11.4 | Fixed |
| A6 | MC CVE-2003-1023, CVE-2004-0226, CVE-2004-0232, CVE-2004-1004, CVE-2004-1005, CVE-2004-1009, CVE-2004-1090 to CVE-2004-1176, CVE-2005-0763 | A bad archive causes a crash, an infinite loop or a large use of memory. | The archive readers and the parsers of `7z` and `bsdtar` output. | Return an error for bad input. Limit the depth of links and the size of the index. Test with bad archives. | 11.4 | Fixed |
| A7 | DC Mantis 1987 | An operation in an archive changes all entries with the same base name. | The archive index. | Find entries by the full path only. | 11.4 | Fixed |
| A8 | DC Mantis 311, 522 | A copy puts a directory into itself. | `tuifile-core/src/ops/plan.rs`. | Compare the resolved paths. Refuse a target in the source. | 11.5 | Fixed |
| A9 | MC, DC | A copy or a move of a file onto the same file deletes the data. The same file can have two names through a link. | The copy engine and the move. | Compare the device and the inode. Refuse the operation. | 11.5 | Safe |
| A10 | MC, DC #2131, #1964 | A move removes the source before the copy is complete. A copy does not find a short write. | The copy engine, the extract job, the upload job. | Remove a source only after `fsync` and the check. Test with a failed write. | 11.5 | Fixed |
| A11 | DC #2324, #1930 | A recursive delete or copy follows a link to a directory. | `ops/remove.rs`, `ops/copy.rs`. | Do not follow links in a recursive operation. Delete the link only. | 11.5 | Fixed |
| A12 | DC #1786 | The conflict rule does not apply to files in a merged directory. | The conflict dialog and the plan. | Apply the rule to each file. | 11.5 | Safe |
| A13 | DC #2770, Mantis 2257 | Trash fails and the program deletes the file permanently. | `ops/trash.rs`. | Show an error. Ask the user before a permanent delete. | 11.5 | Safe |
| A14 | DC Mantis 357 | A rename loses the file. A rename that changes only the case of the name fails. | Shift+F6, the multi-rename job. | Use `renameat2` with `NOREPLACE`. Test a rename that changes only the case. | 11.5 | Fixed |
| A15 | DC #3174 | A batch operation uses the index of a list. The list changes and the operation uses a different file. | The marks, the directory compare, the watcher. | Keep the name of each entry in a job, not the index. | 11.5 | Safe |
| A16 | MC CVE-2021-36370 | The SFTP client does not check the host key. | `tuifile-core/src/remote/sftp.rs`. | Refuse a changed host key. Ask the user for a new host. Test both cases. | 11.6 | Safe |
| A17 | General | The FTPS client does not check the certificate. | `tuifile-core/src/remote/ftp.rs`. | Check the certificate and the host name. Add a test for FTPS. | 11.6 | Safe |
| A18 | Handoff 0049 | An FTP upload is not atomic. Two connections show the same file. | `remote/ftp.rs`, the move. | Write to a temporary name, then rename. Find the same server in a move. | 11.6 | Fixed |
| A19 | DC #1303, BSVD-2025-001 | A crate or a library has a known CVE. A program loads a library from a path that other users can write. | `Cargo.lock`, the external tools. | Add `cargo audit` or `cargo deny` to the checks. Find each external tool with `PATH` only. | 11.6 | Fixed |
| A20 | MC CVE-2023-45925 | An optional part, for example the clipboard, causes a crash. | `tuifile/src/clipboard`, the viewer start. | Show an error when the part is not available. | 11.6 | Fixed |
| A21 | MC CVE-1999-1337 | Other users can read the user names, the passwords and the history in a file. | The state file, the config, the hotlist, the history, the log file and `known_hosts`. | Do not write a password to a file. Write each file with mode 0600. | 11.3 | Fixed |
| A22 | MC CVE-1999-0480, CVE-2000-1108 | Another user puts a link at a path. The program writes through the link to a different file. | The state file, the config, the log file, the temporary files and the socket. | Do not follow a link at the final path when the program makes a file. Test with a link at each path. | 11.3 | Fixed |
| A23 | MC CVE-2001-1429 | A bad file causes a crash of the viewer or the editor. | `tuifile-view/src/load/`, the terminal viewer. | Return an error for bad input. Do not stop the program. Test with bad files of each type. | 11.4 | Fixed |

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

## Notes on step 11.4

- A5: The index holds only names without `..`. The extract job builds
  each path from the tree of the index. The open of a file with Enter
  uses only the last name of the location, in a new private directory. It never follows a link from the archive. The
  tests of `tests/archive_safety.rs` show it for tar, zip and 7z. They
  use `../x`, an absolute name, a link and then a write through the
  link, and a link with a later member below it.
- A5: Fixed: `normalize` refuses a name with a NUL byte or with more than
  4096 bytes. The zip reader reads a backslash as `/`. Thus the name
  `..\..\x` is refused like `../../x`. The single-file reader uses
  `normalize` for the name of its member. A name like `...gz` gave the
  member `..`.
- A5: Fixed: a member below a link or a file is not in the index. In an
  archive, the member `link/passwd` could come after the link `link`.
  The extract job did not write through the link. The index showed the
  member in the directory `link`. The index now removes it.
- A5: Fixed: the extract job refuses a name from a VFS that is not one
  normal path component. This check is a second line of defence.
- A5: The tools `7z`, `bsdtar` and `unrar` write the content of one member
  to the standard output. Our code reads the output. The tools never write
  a file. The extract job writes each file with `create_new` and
  `O_NOFOLLOW` in its own staging directory. A link in the target
  directory that the user made before is not followed. The test
  `existing_link_in_the_target_is_not_followed_for_a_new_directory` shows it.
- A6: Fixed: an index has a maximum of 1,000,000 members and 128 MiB of
  path text. Each parent directory of a member counts as a path. Without
  this limit, one name with 4096 bytes made 4 MiB of parent paths.
- A6: Fixed: the parsers of dates in the `7z` and `bsdtar` output
  overflowed on large numbers. They now refuse a value that is not in the
  range of a date. A table test in `external.rs` has the malformed lines.
- A6: Safe: the index has no resolution of links. Thus a link loop
  `a -> b`, `b -> a` has no effect. The extract job and the lists use
  stacks, not recursion. The test `bad_archives_give_errors_not_panics` cuts
  and changes zip, tar, tar.gz, tar.xz, tar.bz2, tar.zst, 7z, gz, xz, bz2
  and zst files. It gives an error or a result for each file. A panic of a
  reader in the blocking task gives an error text with `panicked`. The test
  checks that the text does not occur.
- A6: Safe: the viewer reads a member with a limit for each type of file
  (`read_more` in `load/mod.rs`). The terminal viewer uses `take`. The
  archive reader writes to a pipe of 64 KiB. It stops when the reader
  closes the pipe. The test `a_decompression_bomb_is_read_in_small_parts`
  shows it.
- A6: Accepted: the output of `7z` or `bsdtar` for one list is in memory
  before the index limit applies. The size of the output is in proportion
  to the size of the archive.
- A7: Safe: the index is a map from the full path. Each lookup uses
  `clean_query` and the full path. The tests use the members `a/x`, `b/x`
  and `x` in the unit tests of `index.rs` and in `archive_safety.rs`.
  The tests read, show and extract each member alone. The external tools
  find a member by the full name. The `7z` call has `-spd`. `bsdtar` gets
  a name with escaped pattern characters.
- A23: Fixed: the loader thread of the viewer did not catch a panic. The
  thread then ended without a result. The window showed "Loading" for
  ever. `guard_load` now catches a panic and shows an error. The calls of
  the image, audio, font, JSON, TOML and YAML libraries use `guarded`.
  The viewer then shows the hex view. The library `ttf-parser` has a
  real panic: a bad font gave `assertion failed` in `parser.rs`. The test
  `garbage_with_each_extension_does_not_panic` finds it.
- A23: Fixed: the image decoder has limits. The maximum side is 16,384
  pixels. The maximum allocation is 512 MiB.
- A23: Safe: `serde_json`, `toml` and `serde_yaml_ng` have a limit for the
  depth of nesting. A file with 100,000 levels gives an error. The text of
  a file that is larger than 8 MiB is not formatted. The YAML alias bomb
  test ends in less than 20 seconds. The PDF worker catches the panics of
  `hayro` already. A huge single line loads.
- A23: Accepted: a local text file larger than 16 MiB is a memory map. A
  program that cuts the file while it is mapped gives the signal SIGBUS
  to the viewer. A fix needs a signal handler or a copy of the file. The
  viewer is a separate program, and the cut of a file that the user views
  is rare. The viewer in the TUI reads the bytes. It does not map files.
- A23: Accepted: the terminal viewer makes one cell for each character of
  a line. A line of 16 MiB uses much memory for each frame. The file
  limit of 16 MiB bounds it. The viewer does not stop.

## Notes on step 11.5

- A8: Fixed: the check compared only the resolved paths. A bind mount
  of the source in the target was not found. The check now also
  compares the device and the inode of each parent of the target with
  the source. The tests use a link to a subdirectory as the target, for
  a copy and for a move. A test with a bind mount needs root.
- A9: Safe: the plan and the move compare the device and the inode of
  the source and the target. A hard link, a link to the directory and a
  second path give the error "the same". An overwrite of a link to the
  source replaces the link. It does not write through the link. In a
  merged directory, the copy writes a temporary file and renames it.
  Thus the source of a hard link stays until the copy is complete.
- A10: Fixed: a move removed each source by its path. When another
  program replaced a source directory with a link after the scan, the
  move removed the files in the target of the link. A source that was
  replaced after its copy was also removed. The move now opens each
  directory below the selected source with `O_NOFOLLOW`. It removes an
  entry only when the device and the inode are the same as in the scan.
  The tests replace a file and a directory during the move.
- A10: Fixed: the upload move removed a local source without a check of
  the inode. The scan now keeps the device and the inode of each local
  source. The test `upload_move_keeps_a_source_replaced_after_its_copy`
  shows it. A download move removes remote sources. A remote VFS has
  no inode. Thus the check does not apply.
- A10: Safe: a move removes a source only after the `fsync` of the
  target and the size check. A write error keeps the source. The test
  `write_error_in_a_move_keeps_the_source` uses a target directory
  without write permission. The upload and the download remove a tree
  only when its copy is complete without a skip. The tests in
  `upload.rs` inject a read error and a wrong size.
- A11: Fixed: see A10 for the move. The delete opens each directory
  with `O_NOFOLLOW` and removes the entries with `unlinkat`. The copy
  copies a link to a directory as a link.
- A11: Accepted: between the check of the device and the inode and the
  removal, another program can replace the entry. The time is
  short. Linux has no removal of an entry with a known inode.
- A12: Safe: the choices "Overwrite all" and "Skip all" apply to each
  file in a merged directory. The test asks one time for two conflicts.
  The conflict dialog has no choice "Overwrite older" and no choice
  "Rename".
- A13: Safe: the move to the trash uses only `rename`. An error shows
  the error dialog with the choices retry, skip and stop. The job never
  deletes an entry after an error. The user must start a permanent
  delete with Shift+F8. The tests use a trash that is a link and a
  trash without write permission.
- A14: Fixed: a rename that changes only the case of a name failed on
  a file system that ignores the case. `RENAME_NOREPLACE` gave
  `EEXIST`. When the old and the new name are the same entry, the
  rename now uses a temporary name. When the second step fails, the
  entry gets its old name again. The rename, the multi-rename and the
  move use the same function.
- A14: Fixed: when the file system does not support `RENAME_NOREPLACE`,
  the move did a check and then a rename. The function now makes a hard
  link and then removes the old name. A hard link never replaces an
  entry. When the removal of the old name fails, the function removes
  the new name again. `EOPNOTSUPP` also starts this procedure. A test
  makes `renameat2` fail and checks the procedure. Accepted: a directory and a file system without hard links
  still use the check and the rename. Another program can make the
  name between the two steps.
- A14: Safe: the multi-rename uses a temporary name for each cycle.
  The tests do swaps, chains and all orders of five names.
- A15: Safe: a dialog keeps the paths of the entries when it opens. A
  job gets paths or locations, not indices. A refresh keeps the marks
  by name. The test `refresh_does_not_change_the_targets_of_a_dialog`
  changes the directory before the confirmation. The directory compare
  uses indices only in one read. It ignores a result after a change of
  a panel.

## Notes on step 11.6

- A16: Safe: the check uses `check_known_hosts_path` of `russh`. A
  hashed entry (`|1|`) and an entry with a port (`[host]:port`) match.
  A different key of the same type gives the error "different" with the
  line number. The error has no choice to accept. A key of another
  type is unknown, as in OpenSSH. The user must confirm it. The
  program writes the new key with mode 0600 only after the user
  accepts. A decline writes nothing and sends no secret. The tests
  `hashed_entry_matches_and_changed_key_is_refused`,
  `other_port_is_another_host`,
  `other_key_type_is_unknown_not_changed`,
  `no_prompter_refuses_unknown_host`, `changed_host_key`,
  `rejected_host_key` and `unknown_host_accept_saves_key` show it.
- A16: Accepted: the reader of `russh` does not know the markers
  `@revoked` and `@cert-authority`, the wildcards and the negation of
  OpenSSH. It ignores such a line. A host with only such lines is
  unknown. The program asks the user. It never accepts silently.
- A17: Safe: FTPS uses the standard verifier of `rustls` with the roots
  of `webpki-roots`. The name for the check is the host of the URL.
  The code has no custom verifier. The tests use the FTP test server
  with TLS and two certificates for tests in `crates/tuifile-core/testdata/tls`.
  A self-signed certificate gives the error `UnknownIssuer`. A
  trusted certificate for `localhost` gives the error "not valid for
  name" for the host `127.0.0.1`. A trusted certificate for the
  address works. The field `extra_roots` of `FtpConfig` adds the test
  root. It is empty in normal use. The test certificates are valid
  until 2036.
- A17: Accepted: FTPS has only explicit TLS (`AUTH TLS`). Implicit TLS
  (port 990) is not available. The user gets a connection error.
- A17: Safe: the password dialog of plain FTP shows "FTP sends the
  password as clear text". A test checks the text.
- A18: Safe: an upload writes a temporary file with a random name in the
  target directory. Then it renames the file. The rename onto an
  existing file moves the old file to a `.old` name first. It restores
  the old file when the second rename fails. The test
  `upload_uses_a_temporary_name_and_replaces_the_target` runs it on the
  FTP test server.
- A18: Fixed: two connections to one server with different users can
  show the same file. A move between them copied the file onto itself
  and then removed the source. A move now compares the server
  (`Vfs::server`, host in lower case and port). The paths of one server
  must differ. The same path gives the error "the same file". A copy
  is not affected. The URL parser changes the host to lower case, so
  `FTP://Host` and `ftp://host` share one connection.
- A18: Accepted: the program cannot find the same file in some cases.
  The cases are two host names of one server, a link on the server, and
  the chroot of an FTP server. In a chroot, one file has two paths for
  two users. A move between such paths is not found as the same file.
- A18: Fixed: a move removes a remote source only after it reads the
  metadata again. When the size or the time changed after the scan, the
  program keeps the source and shows an error. This guard does not find
  a copy onto the same file, because that copy keeps the size and the
  time.
- A18: Fixed: the program reads the server of the target one time for
  each job.
- A18: Fixed: the exit waits at most one second for the connections
  (`Runtime::shutdown_timeout`). `close_session` of `russh-sftp` only
  sends a message and does not block.
- A18: Fixed: the program closes all connections when it stops. The
  wait is at most one second. A server that does not answer does not
  block the exit.
- A19: Fixed: `deny.toml` has the checks `advisories`, `licenses`,
  `bans` and `sources`. A GPL, AGPL or LGPL license is not in the
  list. The crates `self_cell` (GPL-2.0-only) and `r-efi` (LGPL) have an
  alternative license. `cargo deny check` passes. Duplicate versions
  give warnings only. The Git hook runs the check. It skips it with a
  warning when `cargo-deny` is not installed or when the database is
  not available.
- A19: Accepted: five advisories have no fixed version. `deny.toml`
  lists them with the reason:
  - RUSTSEC-2023-0071, `rsa` 0.10.0-rc.18, timing leak (CVSS 5.9). It
    is used by `russh` for RSA keys. The client signs only with the
    local key of the user. No fix exists.
  - RUSTSEC-2025-0141, `bincode` 1.3.3, unmaintained. `syntect` of the
    viewer uses it.
  - RUSTSEC-2024-0436, `paste` 1.0.15, unmaintained. It is a macro crate
    for the build.
  - RUSTSEC-2026-0192, `ttf-parser` 0.25.1, unmaintained. The viewer
    uses it for fonts. See A23.
  - RUSTSEC-2024-0449, `unsafe-libyaml` 0.2.11, unmaintained. The
    viewer uses it for YAML.
- A19: Fixed: the search of a program in `PATH` used an empty or a
  relative entry as the current directory. The functions `find_in` of
  the archive reader and `in_path` of the external programs now use
  only absolute entries. The viewer program is the sibling of the
  executable (an absolute path) or a name in `PATH`. No code loads a
  library by name. The crate `libloading` is a dependency of `winit`
  and `glutin` in the viewer only.
- A20: Safe: the clipboard functions return an error text. The test
  `no_wayland_gives_errors_not_a_panic` runs in a child process without
  `WAYLAND_DISPLAY`. The status bar shows the error text.
- A20: Fixed: when the viewer stopped before it connected (for example
  without Wayland), the program showed nothing. `ViewerClosed` now has
  the field `failed`. The status bar shows "The viewer did not start. It
  needs a Wayland session". A missing viewer program gave a message
  already.
- A20: Fixed: a failed directory watcher (limit of inotify reached)
  only wrote a log line. The status bar now shows one warning that
  tells the user to press Ctrl+R. The test
  `a_failed_watch_gives_a_notice_once` shows it.
- A20: Safe: a missing `xdg-open`, `7z`, `bsdtar`, `unrar`, `ffmpeg`,
  `ffprobe` or `pdftoppm` gives a message with the name of the tool.
  The test `missing_open_program_gives_a_status_message` and the tests
  of `missing_tool_message` show it.
