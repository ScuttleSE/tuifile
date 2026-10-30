# Handoff 0035: Step 9.2, the find dialog and the result window

## Goal

Add Alt+F7 to `tuifile`. The find dialog starts a search. The result
window shows the results with a fuzzy filter. Enter goes to the result.
F3 shows it.

## Commits

- `93c69a1` dialog: Add the form dialog with labeled fields
- `679e370` tuifile: Add the find dialog and the result window

## State

Step 9.2 is complete. All checks pass.

The form dialog is in `crates/tuifile/src/dialog.rs`:

- `Field { label, input }` and `Field::new(label, text)`.
- `Dialog::form(title, lines, fields, buttons, purpose)`. A form has
  `input: None`, a list `fields` and an index `focus`. The focus
  runs through the fields and then through the buttons.
- Tab and Shift+Tab move the focus. Enter in a field pushes button 0.
  Enter on a button pushes that button. Left and Right move the text
  cursor in a field and select a button on a button.
- `field_text(i)`, `focused_field()` and `button_focused(i)`.
- `ui::draw_dialog` draws a label line and an input line for each field.
  Only the focused field shows the cursor. `DialogLayout` counts two
  lines for each field. Mouse clicks on buttons work as before.
- Dialogs with one input line do not change.

The find feature:

- `Action::Find` (config name `find`). Alt+F7 in `Keymap::double_commander`.
- `Purpose::Find { start }`, `FIND_BUTTONS`. `App::open_find` opens the
  form. An archive gives a notice dialog. `finish_dialog` reads the two
  fields and calls `App::start_find`.
- `App::start_find` makes the window, sets a new generation and runs
  `find::run` in `spawn_blocking`. The sink sends
  `AppEvent::Find { generation, event }`. A bad pattern sends
  `AppEvent::FindFailed`. The app closes the window and shows an error
  in the status bar. The app drops events with an old generation.
- `crates/tuifile/src/find_window.rs`: `FindWindow` (the state),
  `FindAction`, `SearchState`. The window keeps the hits, the labels
  (path relative to the start, `/` after a directory), the shown
  indices, the selection and the offset. Methods: `apply(FindEvent)`,
  `push_filter`, `pop_filter`, `select`, `move_selection`, `fix_scroll`,
  `handle(action, page)`, `go_target()` and `view_target()`.
- `Keymap::results()` and `Keymap::results_action(&key)`. The second
  function adds text keys as `FindAction::Char`. `Action::Results(a)`
  carries the action. `App::handle_find_action` does Confirm, View and
  Close. `FindWindow::handle` does the movement and the filter.
- Enter closes the window and calls `navigate(Some((parent, Some(name))))`.
  F3 calls the new `App::start_viewer(location)` (split from
  `open_viewer`). A directory gives a status message. Esc and F10 set
  the stop flag and close the window.
- Mouse: `App::handle_find_mouse`. The wheel moves the selection by 3.
  A click selects. A double click does Enter. The function key bar
  uses `find_keys` while the window is open.
- Drawing: `ui::FindAreas { window, filter, list }` and
  `ui::find_list_rows(screen)`. `draw_find` draws over the area of both
  panels after the panels, the status bar and the key bar. It uses the
  accent border and a title with the start directory. The filter line
  shows "N of M · state". Directories have the dir color. The selected
  row has the cursor color. It draws only the visible rows.

The overlay pattern has five parts:

- A field `Option<State>` in `App`.
- A keymap field.
- A branch in `handle_input` after the viewer branch.
- A mouse branch before the viewer branch.
- A draw call in `ui::draw` after the key bar.

The viewer draws over the window and gets the keys first.

Tests: the form focus (`dialog`), the layout of a form (`ui`), the
window state (`find_window`), the keymap and the action name, and three
app tests. They cover the dialog, the window, the filter, Enter, F3,
Esc, the generation drop and the bad pattern. No test covers the mouse
in the result window.

## Open problems

- The window ranks all results again for each key of the filter and for
  each batch when a filter is active. `fuzzy_rank` is not incremental. A
  list with more than 50,000 results can be slow. A later step can rank
  only the new hits and merge them, or run the rank in a background task.
- The key bar shows the normal labels while the window is open.
- A hit in a hidden directory does not get the cursor when the panel
  hides hidden entries.

## Next step

Step 9.3 of milestone 9. In `tuifile`, add Ctrl+S, the quick filter of
the active panel. Read the section "Quick filter" in `docs/PLAN.md`. Add
`Action::QuickFilter` with the config name `quick_filter`. Use
`tuifile_core::find::FuzzyFilter` or `fuzzy_matches`. Show the filter
line in the bottom border of the panel. Keep the entry `..`. Keep the
order of the entries. Write tests for the state code. Do not prepare a
UAT before the end of the milestone.

## Files to read

- `docs/PLAN.md`: the section "Quick filter".
- `crates/tuifile/src/panel.rs`: the tab, the entries and the view.
- `crates/tuifile/src/find_window.rs`: the example of a filter with a keymap.
- `crates/tuifile-core/src/find.rs`: `FuzzyFilter` and `fuzzy_matches`.
- `docs/glossary.md`: the terms.
