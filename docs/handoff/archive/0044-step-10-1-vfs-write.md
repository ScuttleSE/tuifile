# Handoff 0044: step 10.1, the VFS write functions

## Goal

Prepare the core for a remote VFS. Add the write functions of the VFS
trait, the URL parser, the section `[[connection]]` of the config and
the SFTP test server.

## Commits

- `b3df368` docs: Write the design and the steps of milestone 10
- `cd72906` core: Add the SFTP test server
- `37bd55b` core: Add the write functions of the VFS and connections

## State

- The `Vfs` trait has `url`, `is_writable`, `create_dir`,
  `remove_file`, `remove_dir`, `rename`, `create_new`, `set_metadata`
  and `symlink`. The default functions give `Unsupported`.
- `VfsWriter` writes a new file. `finish` calls `fsync` when the
  protocol can.
- `Location::display` shows the URL of a remote VFS. `is_remote` is new.
- `remote::url` parses `sftp`, `ftp` and `ftps` URLs.
- `Config::connections` keeps the section `[[connection]]`.
  `write_connections` writes it.
- `remote::test_server` has an SFTP server for the tests.

## Open problems

- The client `SftpSession` of `russh-sftp` has no
  `posix-rename@openssh.com`. The VFS must use `RawSftpSession`.

## Next step

Do step 10.2: the SFTP VFS in `crates/tuifile-core/src/remote/sftp.rs`.

## Files to read

- `docs/PLAN.md`: the section "Remote file systems".
- `crates/tuifile-core/src/vfs/mod.rs`: the VFS trait.
- `crates/tuifile-core/src/remote/test_server/sftp.rs`: the test server.
