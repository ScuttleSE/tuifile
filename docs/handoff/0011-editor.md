# Handoff 0011: Editor

## Goal

Do step 3.4. Add the editor (F4).

## Commits

- `7296440` app: Add the editor (F4)

## State

- The module `external` finds the editor, finds a terminal emulator
  and runs programs. Its functions block. The app calls them in
  `spawn_blocking`.
- An action sets `App::external`. The event loop runs the request.
- Terminal mode: `terminal::suspend` and `terminal::resume` give the
  terminal to the program and take it back. A test in a pseudo
  terminal showed that the editor gets the file and that the TUI
  comes back.
- Window mode: the editor runs in a terminal emulator. The TUI
  continues.

## Open problems

- The open problems of handoff 0006 are in the archive. Read them in
  `docs/handoff/archive/0006-file-operations.md`. They stay.
- Window mode cannot know if the editor is a graphical program. It
  always starts a terminal emulator.

## Next step

Do step 3.5 of milestone 3: the command line. Use
`External::Shell`. Then prepare UAT 03.

## Files to read

- `crates/tuifile/src/external.rs`: `External`, `capture`.
- `crates/tuifile/src/app.rs`: `spawn_external`, `run_suspended`.
