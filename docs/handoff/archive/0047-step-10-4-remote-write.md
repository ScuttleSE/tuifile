# Handoff 0047: step 10.4, write operations on a remote VFS

## Goal

Add the upload job, move, make directory, rename and delete on a remote
VFS.

## Commits

- `a48796d` remote: Add upload, move and delete on a remote VFS

## State

- `crates/tuifile-core/src/ops/upload.rs` has `run_upload`,
  `run_download` and `run_vfs_delete`.
- An upload writes `.tuifile-<random>.part`, checks the size, sets the
  metadata, then renames the file.
- A move removes a source only after its full copy. A local source is
  removed with the descriptor code in `ops/remove.rs`.
- F7, F8, Shift+F8 and Shift+F6 work on a remote panel. F4 shows a
  message.
- Opus reviewed the change.

## Open problems

- Two connections to the same server can show the same file. A move
  with an overwrite can then remove the new file.
- The server resolves links in a remote path. The client cannot stop
  this.
- A move from a remote panel starts the progress again for each
  source.

## Next step

Do step 10.5: the FTP and FTPS VFS with `suppaftp`, the FTP test server
with `libunftp` and `cargo xtask demo-server`.

## Files to read

- `docs/PLAN.md`: the section "Remote file systems".
- `crates/tuifile-core/src/remote/sftp.rs`: an example of a remote VFS.
- `crates/tuifile/src/app/connect.rs`: the function `connect_session`.
