# Handoff 0021: milestone 6 and UAT 06

## Goal

Do all steps of milestone 6: archives in the VFS. Prepare UAT 06.

The user asked for all steps in one session. Thus this handoff tells
about steps 6.1 to 6.5.

## Commits

- `d6827a9` vfs: Add read access to archives
- `7c63c26` app: Open archives as directories
- `6ebcb0d` ops: Copy entries from an archive with F5
- `6dc035d` vfs: Read more archive formats with external tools
- `31a8a51` ops: Pack the marked entries with Alt+F5
- `d176f8e` xtask: Add archives to the demo directory
- `1772710` ops: Make the pack runner safe against changes of files
- The commit of this handoff: docs: Prepare UAT 06 and write handoff 0021

## State

- `tuifile-core/src/archive/`: the archive VFS. Pure Rust crates read
  zip, tar, tar.gz, tar.bz2, tar.xz, tar.lzma, tar.zst, 7z, gz, bz2,
  xz and zst. The tools `7z`, `bsdtar` and `unrar` read rar, iso,
  cpio, cab, deb, rpm, msi, wim, lzh and arj.
- `tuifile-core/src/ops/extract.rs`: the extract runner. It uses a
  staging directory and the transfer runner. Opus reviewed it.
- `tuifile-core/src/ops/pack.rs`: the pack runner. Opus reviewed it.
- `tuifile`: Enter opens an archive. Backspace leaves it. F3, F5 and
  Alt+F5 operate. Write operations in an archive show an error.
- `docs/PLAN.md`, section "Archives in the panel", tells the behavior.

## Open problems

- The `unrar` parser has no test with real output.
- When an extracted directory goes into a directory that exists, the
  transfer runner copies its content again.
- The extract runner does not keep the modification time of
  directories. 7z archives do not keep links, modes and times.
- The program reads a tar member from the start of the archive. A
  large compressed tar is slow for F3 and Enter.
- The program reads an archive again each time that the user opens it.
- The labels of the function key bar do not show Alt+F5.

## Next step

UAT 06. The user does the tests in `docs/uat/06-archives.md`. Then
write the problems in the section "Changes from this UAT" and fix
them. Each fix is one commit.

## Files to read

- `docs/uat/06-archives.md`: the tests.
- `docs/PLAN.md`: the sections "Archives" and "Archives in the panel".
