# Handoff 0009: Mouse on the headers, the bars and the dialogs

## Goal

Do step 3.2. Add the mouse to the column headers, the function key
bar and the dialog buttons.

## Commits

- `dff0db7` ui: Add the mouse to the headers, keys and dialogs

## State

- All mouse events in the section "Mouse" of `docs/PLAN.md` work.
- `Action::FunctionKey` finds the action of the key in the keymap.
- `ui::DialogLayout` gives the area of each dialog button.
- When a dialog is open, only a left click on a button has an effect.

## Open problems

- The open problems of handoff 0007 stay.

## Next step

Do step 3.3 of milestone 3: the terminal viewer (F3). Read the file in
a background task. Show text or hex. Add wrap, search and scroll.

## Files to read

- `crates/tuifile/src/app.rs`: `handle_input` and `AppEvent`.
- `crates/tuifile/src/ui.rs`: `draw`.
