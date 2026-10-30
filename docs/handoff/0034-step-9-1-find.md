# Handoff 0034: Step 9.1, the find module

## Goal

Add the module `find` to `tuifile-core`. It does the search for files
and the fuzzy match.

## Commits

- `4169399` core: Add the find module

## State

The module `crates/tuifile-core/src/find.rs` is complete and has tests.

- `FindSpec { start, names, text, block_size }` and
  `FindSpec::new(start)`. The default name pattern is `*`.
- `run(spec: &FindSpec, stop: &AtomicBool, sink: impl FnMut(FindEvent))
  -> Result<(), String>` blocks. Run it in a background thread. An
  invalid name pattern gives `Err` and no events.
- `FindEvent::Hits(Vec<FindHit>)`, `FindEvent::Errors(u64)` (the total
  up to now) and `FindEvent::Done { found, errors, stopped }`. The
  last event is always `Done`.
- `FindHit { path: PathBuf, is_dir: bool }`. The path is the full path.
- A batch has a maximum of 256 hits. The search flushes after 50 ms.
- `FuzzyFilter::new(query)`, `score(&mut self, &str) -> Option<u32>`,
  `matches(&mut self, &str) -> bool` and `is_empty()`.
- `fuzzy_matches(query, &[S]) -> Vec<usize>` keeps the original order.
- `fuzzy_rank(query, &[S]) -> Vec<usize>` puts the best match first.
  Equal scores keep the original order.
- An empty query matches all entries.

Rules: the name patterns use `config::pattern_set` and match the file
name. Lower-case text ignores the case of ASCII letters. A symbolic link
to a directory is a hit but the search does not enter it. A text search
matches only regular files.

## Open problems

- None.

## Next step

Step 9.2 of milestone 9. In `tuifile`, add Alt+F7. Build the find
dialog with the fields Name and Text. Run `find::run` in a thread with
a stop flag. Build the result window with the fuzzy filter. Enter goes
to the result in the active panel. F3 shows it. Esc and F10 stop the
search. Show an error in an archive. Prepare a UAT only at the end of
the milestone.

## Files to read

- `docs/PLAN.md`: the section "Search".
- `crates/tuifile-core/src/find.rs`: the API.
- `docs/glossary.md`: the terms.
