# Handoff 0004: Fixes from UAT 01

## Goal

Fix the problems from the first round of UAT 01. Prepare the second
round.

## Commits

- `474aab6` ui: Use phosphor colors in the function key bar
- `2ffd962` vfs: Show dangling links and link loops in the crit color
- `bd1206b` panel: Do not enter a directory that cannot be read
- `dbd500c` ui: Show a message when the terminal is too small
- `29f0ef8` state: Open the last directories again at the start
- `82cbfda` app: Abstract the input and the backend
- `9e294e1` window: Show the TUI in a Wayland window
- `3a9ce6b` contrib: Add a sway rule for the tuifile window

## State

- Window mode is the default when `WAYLAND_DISPLAY` is set. eframe runs
  on the main thread. The event loop runs on a second thread.
- `GridBackend` keeps the cell grid. The window paints the grid.
- `--terminal` selects terminal mode with crossterm.
- `state.toml` in the state directory keeps the directories, the sort
  orders and the hidden flag.

## Open problems

- In terminal mode, Ctrl+F3 does not operate in terminals without the
  kitty keyboard protocol, for example Terminator. crossterm reads the
  key as a cursor position report.
- Window mode has no bold font. Color emoji show as monochrome glyphs.
- A stop with SIGTERM does not save the state.

## Next step

Do the second round of UAT 01. The user does the tests R1 to R8 in
`docs/uat/01-tui-skeleton.md`. Then fix the problems.

## Files to read

- `AGENTS.md`: the section "UAT".
- `docs/uat/01-tui-skeleton.md`: the tests and the results.
- `crates/tuifile/src/window.rs`: window mode.
