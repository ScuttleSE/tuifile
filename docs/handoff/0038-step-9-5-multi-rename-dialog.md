# Handoff 0038: Step 9.5, the multi-rename dialog

## Goal

Add Ctrl+M to `tuifile`. The multi-rename dialog shows the list of the
new names. The job renames the entries.

## Commits

- `fe361cc` ops: Add the multi-rename job
- `a97e910` docs: Describe the targets and the keys of multi-rename
- `9f8d096` tuifile: Add the multi-rename dialog on Ctrl+M

## State

Step 9.5 is complete. All checks pass. No UAT is ready. The UAT of
milestone 9 comes after step 9.7.

- `Action::MultiRename` (config name `multi_rename`) opens the dialog.
  `Action::MultiRenameDialog(RenameAction)` carries the actions in the
  dialog. Ctrl+M is bound in `Keymap::double_commander`.
  `Keymap::multi_rename()` and `Keymap::multi_rename_action` are the
  keymap of the dialog. The second function adds the text keys.
- Terminal mode pushes `DISAMBIGUATE_ESCAPE_CODES`. Thus Ctrl+M arrives
  as `Char('m')` with Control. A test in `window/keys.rs` checks that
  window mode does the same. A terminal without the kitty protocol sends
  Enter. `docs/PLAN.md` tells this.
- `crates/tuifile/src/multi_rename.rs` keeps the state: `MultiRename`,
  `RenameAction` and the focus indices `FOCUS_*`. The fields are Name
  pattern, Search, Replace, Regex, Case and the counter (start, step,
  digits). `recompute` calls `tuifile_core::rename::plan` for each change.
  A pattern error or a counter that is not a number sets `error()`. Then
  `can_rename()` is false. It is also false for a problem and for no
  change. Space is a character in a text field. It changes Regex and Case
  when they have the focus.
- `App::open_multi_rename` takes `Tab::target_entries` (never `..`, no
  marks that the filter hides). `others` are the names of
  `Tab::all_entries` (new accessor) that are not targets. An archive gives
  a notice dialog. No target gives a status message.
- `App::multi_rename` is the overlay (`Option<MultiRename>`). It has its
  own keymap, a branch in `handle_input`, a mouse branch
  (`handle_rename_mouse`) and a branch for the function key bar. The
  wheel scrolls. A click focuses a field. A click on Regex or Case
  changes it. A click on a button pushes it.
- `ui::draw_multi_rename` and `ui::RenameAreas` draw it over the panels.
  A changed name has the normal color. An unchanged name is muted. A
  problem has the Crit color and a short reason. The error line under the
  fields has the Crit color.
- `JobSpec::MultiRename { dir, pairs }` has the title "Multi-rename". It
  calls `run_multi_rename`. The job gives the pairs that change.
- After the job: `job_done` reloads both panels. The cursor goes to the
  new name of the cursor entry. A job without a skip or a stop removes
  all marks of the panel (the same rule as the other jobs). When
  `Report::left` has paths, a dialog lists them.

Tests cover the state (`multi_rename`), the keymap, the action name, the
job title and a job with a swap. Four app tests cover the job, the cursor
entry with an existing name, marks hidden by the filter, and an archive.
One test covers the click areas.

## Open problems

- `Report::left` has no test in the app. It needs a failed restore.
- When the last `fsync` fails, the job shows an error and stops. The
  list of `left` is lost (see handoff 0037).
- The mouse in the dialog has only the test of the click areas.
- The key bar shows the normal labels while the dialog is open.
- The wheel and the clicks do not set the text cursor in a field.
- Marks that the filter hides also go away after a clean job.

## Next step

Step 9.6 of milestone 9. Add Shift+F2, the directory compare, in
`tuifile-core` and `tuifile`. Read the section "Directory compare" in
`docs/PLAN.md`. Do the compare in `tuifile-core` with tests. Then show
the result in the panels. The step is complete when the checks pass.

## Files to read

- `docs/PLAN.md`: the section "Directory compare".
- `crates/tuifile/src/panel.rs`: the tab, the marks and the view.
- `crates/tuifile/src/multi_rename.rs` and `find_window.rs`: the overlay
  patterns.
- `docs/glossary.md`: the terms.
