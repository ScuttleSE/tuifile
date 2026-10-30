# Handoff 0008: Mouse in the panels

## Goal

Do step 3.1. Add the mouse to the panels in terminal mode and in
window mode.

## Commits

- `a3384c6` docs: Write the steps of milestone 3
- `13be53b` panel: Add the mouse to the panels

## State

- The module `mouse` has `MouseInput`, `ClickTracker` and `action`.
  The function `action` gives an action for each mouse input.
- `ui::Areas` gives the areas of the screen. The drawing code and the
  mouse code use the same areas.
- `App::handle_mouse` finds double clicks and starts the action.
- Terminal mode enables the mouse capture. Window mode converts the
  egui events in `window/keys.rs`.
- A click on a header or on a border makes the panel the active panel.

## Open problems

- The headers, the function key bar and the dialog buttons do not
  use the mouse. Step 3.2 adds them.
- The open problems of handoff 0007 stay.

## Next step

Do step 3.2 of milestone 3. A click on a column header sorts by the
column. A click on the function key bar starts the action of the key.
A click on a dialog button pushes the button.

## Files to read

- `crates/tuifile/src/mouse.rs`: the conversion of mouse inputs.
- `crates/tuifile/src/ui.rs`: `Areas`, `header_line`, `draw_dialog`.
