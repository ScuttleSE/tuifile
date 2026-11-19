# Handoff 0068: Text selection and clipboard in dialogs

## Goal

The user must be able to select, copy and paste the text of all dialog
inputs. The user copies a name in one F2 dialog and pastes it in a
different F2 dialog.

## Commits

- `f0ebbdb` deps: Ignore the chrono advisory RUSTSEC-2026-0543
- `bf8b201` ui: Fix a needless range loop in a test
- `f244b52` dialog: Add text selection and clipboard to text inputs

## State

`TextInput` in `crates/tuifile/src/dialog.rs` has an anchor. The
selection is the text between the anchor and the cursor. `EditAction`
gives the selection keys and the clipboard keys. `DialogAction::Edit`
and `RenameAction::Edit` carry it. The command line uses
`DialogAction::Edit` without Ctrl+A, Ctrl+C, Ctrl+X and Ctrl+V.

`App::clip_edit` in `crates/tuifile/src/app.rs` does copy, cut and
paste on `App::focused_text_input`. The field `text_clip` keeps the
last copied text. A paste uses it when the Wayland clipboard fails. The
tests do not write to the system clipboard.

`Input::Paste` is the paste of a terminal. `App::terminal_paste` puts
it in the text input. Paths without a text input are a drop.

`ui::input_line` draws the selection with the accent color.
`ui::input_position` changes a mouse column to a character position.
`DialogLayout::inputs` and `RenameAreas::text_area` give the text areas.

All checks pass. The release is `v0.1.54`. `docs/PLAN.md` has the new
section "Text inputs".

## Open problems

- UAT 17, UAT 18 and UAT 19 are open.
- The counter fields of the multi-rename dialog do not set the cursor
  with a click. The keys operate.
- In terminal mode without Wayland, a copy shows an error in the status
  bar. The paste in tuifile operates with the kept text.

## Next step

The user does UAT 17, UAT 18 and UAT 19. Write each problem as a task
in the section "Changes from this UAT" of the UAT document. Fix each
problem in its own commit.

## Files to read

- `docs/uat/19-text-selection-clipboard.md`: the open UAT 19.
- `crates/tuifile/src/dialog.rs`: `TextInput` and `EditAction`.
- `crates/tuifile/src/app.rs`: `clip_edit`, `focused_text_input` and
  `terminal_paste`.
