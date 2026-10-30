# Handoff 0046: step 10.3, the remote VFS in the panel

## Goal

Open SFTP connections in a panel. Add the connection menu and the
dialogs for the host key and the password.

## Commits

- `3d6a0ff` remote: Open SFTP connections in the panel

## State

- The code is in `crates/tuifile/src/app/connect.rs`. It has the
  connection pool, the prompter, the connection menu and the download
  for the viewer.
- Ctrl+F opens the connection menu. Ctrl+Shift+F closes the remote VFS
  of the active panel. The keymap now keeps Shift with Ctrl and a
  letter.
- The secret dialog shows `*` for each character.
- F5 from a remote panel to a local panel uses the extract job.
- Other write operations on a remote panel show the message "This
  operation is not available on a remote directory yet".

## Open problems

- The tests use a fake VFS. Nobody tested a real connection in the app.
- The viewer title shows the path of the temporary copy.
- Back in the history to a remote location opens the connection again.
- The program does not close the connections when it stops.

## Next step

Do step 10.4: the upload job, move, F7, F8 and Shift+F6 on a remote
VFS. Remove the "not available" messages. Ask Opus for a review.

## Files to read

- `docs/PLAN.md`: the sections "Remote file systems" and "Integrity
  of files".
- `crates/tuifile/src/app/connect.rs`
- `crates/tuifile-core/src/ops/extract.rs`: the download job.
