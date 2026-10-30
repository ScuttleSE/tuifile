# Handoff 0045: step 10.2, the SFTP VFS

## Goal

Add the SFTP VFS to the core.

## Commits

- `e48f3e9` core: Add the SFTP VFS

## State

- `remote::sftp::SftpVfs::connect` opens a connection. The trait
  `Prompter` asks the user to accept a host key and to give a password
  or a passphrase.
- The VFS checks the host key with `known_hosts`. A changed key gives
  an error without a prompt.
- The authentication order is the SSH agent, the identity, the default
  keys and then the password.
- All read functions and write functions of the VFS trait work. The
  VFS uses `posix-rename@openssh.com` when the server has it.
- The VFS opens a lost connection again one time.

## Open problems

- The first batch of `read_dir` comes after the full list arrives.
- An operation can run two times when the connection stops after the
  server did the operation.
- Passwords in memory are not set to zero after use.

## Next step

Do step 10.3: the connection menu and the remote VFS in the panel.

## Files to read

- `docs/PLAN.md`: the section "Remote file systems".
- `crates/tuifile-core/src/remote/sftp.rs`: the public functions.
