# Handoff 0002: Core VFS and sort

## Goal

Do step 1.1 of milestone 1. Add the location, the VFS, the entry model
and the sort orders to `tuifile-core`.

## Commits

- `cc4cca8` core: Add locations, the VFS trait and the local VFS

## State

- `Location` has a VFS (`Arc<dyn Vfs>`) and a path. Two locations are
  equal when the VFS IDs and the paths are equal.
- The `Vfs` trait has `id`, `read_dir`, `metadata` and `open_read`.
  `read_dir` returns a tokio channel receiver. The VFS sends the entries
  in batches. When the receiver closes, the read stops.
- `LocalVfs` reads in a blocking task. It does not follow symbolic links
  for metadata. It records the link target and if the link points to a
  directory.
- `Entry` uses 64 bytes without the name. A test checks this size.
- `sort_indices` returns a list of indices. Directories come first.
  `SortCache` keeps one folded name for each entry. Use `push_batch`
  when a new batch arrives.
- Benchmark results for 100,000 entries: full read 130 ms, cache and
  sort by name 37 ms, sort by size 34 ms. All files in the benchmark
  have the size 0. Thus the sort by size also compares the names.

## Open problems

- The full sort of 100,000 entries takes approximately 35 ms. Step 1.4
  must do the sort in a background task, or the TUI can stop for 2
  frames.

## Next step

Do step 1.2 of milestone 1 in `docs/STATUS.md`. In `tuifile`, add the
terminal start and stop, the panic hook and `tracing` to a file. Then
add the event loop, the `Action` enum and the navigation keymap.
The panic hook must restore the terminal.

## Files to read

- `AGENTS.md`: the rules.
- `docs/PLAN.md`: the sections "Modules of `tuifile`", "Rules of the
  design" and "Keymap".
- `crates/tuifile-core/src/lib.rs`: the public API.
