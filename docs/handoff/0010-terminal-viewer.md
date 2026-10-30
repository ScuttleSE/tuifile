# Handoff 0010: Terminal viewer

## Goal

Do step 3.3. Add the terminal viewer (F3).

## Commits

- `ca8447e` viewer: Add the terminal viewer (F3)

## State

- The module `viewer` keeps the state. `ui::draw_viewer` draws it.
- `viewer::load` reads the file through the VFS in a tokio task. The
  result comes back as `AppEvent::ViewLoaded`.
- The keys of the terminal viewer are in `docs/PLAN.md`, in the
  section "Keys of the terminal viewer".
- The search runs in the UI thread on the data in memory. The data is
  a maximum of 16 MiB.

## Open problems

- The terminal viewer does not detect the encoding. It shows UTF-8 and
  replaces other bytes with `�`.
- The open problems of handoff 0007 stay.

## Next step

Do step 3.4 of milestone 3: the editor (F4). Terminal mode stops the
TUI, runs `$EDITOR` and starts the TUI again. Window mode starts the
editor in a terminal emulator.

## Files to read

- `crates/tuifile/src/main.rs`: `run_terminal`.
- `crates/tuifile/src/terminal.rs`: `TerminalGuard`.
- `crates/tuifile/src/app.rs`: `App::run`.
