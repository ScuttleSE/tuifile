# Handoff 0001: Scaffolding

## Goal

Prepare the repository for the development of the program. Milestone 0.

## Commits

- `5cc5db8` Add the Cargo workspace
- `cbb1985` docs: Add the plan, the glossary and the agent rules
- `f5299f4` Add a pre-commit hook for the checks
- `eab46ec` xtask: Add doclint, a checker for STE rules
- `c546425` docs: Add the rules for speed and file integrity

## State

- The workspace has the crates `tuifile`, `tuifile-view`, `tuifile-core`
  and `xtask`. The crates `tuifile` and `tuifile-view` only print their
  version.
- `cargo xtask doclint` checks the documents in `.doclint`. With
  `--comments`, it also checks the Rust doc comments.
- `scripts/pre-commit` runs all checks. Install it with the command in
  `AGENTS.md`.
- The remote `origin` is
  `ssh://git@git.hemmalab.se:2222/scuttle/tuifile.git`. The branch is
  `main`.
- The toolchain is stable Rust 1.99, edition 2024.

## Open problems

- None.

## Next step

Do step 1.1 of milestone 1 in `docs/STATUS.md`. Make these parts in
`tuifile-core`:

- A `Location` type: a VFS handle and a path.
- A `Vfs` trait with these functions: read a directory, get the
  metadata, open for read. Make the trait usable from tokio tasks.
- The local VFS. Do not follow symbolic links when you read the
  metadata.
- A compact `Entry` type: name, type, size, modification time,
  permissions, link target. Obey the memory target in `docs/PLAN.md`.
- Sort orders: name (natural order), extension, size, time. Put the
  directories first. Use a cache of sort keys.
- Unit tests and a `criterion` benchmark for the read and the sort of a
  directory with 100,000 entries.

Ask the Opus model to design the `Vfs` trait first, because the
archives (milestone 6) and SFTP (milestone 10) use it too. Give the
implementation to a Sonnet subagent.

## Files to read

- `AGENTS.md`: the rules.
- `docs/PLAN.md`: the sections "Rules of the design", "Speed and
  response" and "Archives".
- `docs/glossary.md`: the terms.
