# Handoff 0003: TUI skeleton

## Goal

Do steps 1.2 to 1.5 of milestone 1. Prepare UAT 01.

## Commits

- `d89a0a8` xtask: Add demo-dir, a generator of test data
- `0818d5f` tuifile: Add the event loop, actions and the keymap
- `dcf0031` panel: Add two panels with navigation and sort
- `4b80ebc` tuifile: Add the status bar, the key bar and async sort
- `0f91d16` ui: Add column headers and fix the size in the status bar

## State

- `tuifile` is a library and a binary. The modules are `app`,
  `action`, `keymap`, `panel`, `terminal`, `theme` and `ui`.
- The event loop gets keys and `AppEvent` messages. It draws only after
  a change.
- Each tab reads its directory in a task. A generation number stops old
  batches. A tab with 5,000 or more entries sorts in a blocking task.
- The status bar and the function key bar are complete. Only F10 has
  an action.
- `cargo xtask demo-dir <path>` makes the test data.
- A frame with 100,000 entries draws in 0.5 ms.

## Open problems

- crossterm asks the terminal if it supports the keyboard protocol.
  When the terminal does not answer, the start takes 2 seconds. A real
  terminal answers immediately.
- Without the keyboard protocol, Ctrl+H arrives as Backspace. Then
  Ctrl+H opens the parent directory.
- No test was done in a real terminal by an agent.

## Next step

Do UAT 01. The user does the tests in `docs/uat/01-tui-skeleton.md`.
Then write each problem as a task in the UAT document and fix it.

## Files to read

- `AGENTS.md`: the rules, the section "UAT".
- `docs/uat/01-tui-skeleton.md`: the tests and the results.
- `crates/tuifile/src/app.rs`: the event loop.
- `crates/tuifile/src/panel.rs`: the tab logic.
