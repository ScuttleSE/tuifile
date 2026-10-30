# Handoff 0036: Step 9.3, the quick filter

## Goal

Add Ctrl+S to `tuifile`. It opens the quick filter of the active panel.

## Commits

- `4d88969` tuifile: Add the quick filter of the panel on Ctrl+S

## State

Step 9.3 is complete. All checks pass.

- `Tab` keeps `base` (the sorted rows without hidden entries) and
  `view` (the rows that show). `install_view` and `set_filter` compute
  `view` from `base`. A longer filter text tests only the rows of `view`.
- Methods of `Tab`: `filter`, `filter_open`, `has_filter`, `open_filter`,
  `keep_filter`, `clear_filter`, `push_filter` and `pop_filter`.
- The fuzzy match uses `tuifile_core::find::FuzzyFilter` on the entry
  name. The row `..` always shows. The order stays the sort order.
- The cursor stays on the same entry. When the entry does not show, the
  cursor goes to the first entry.
- The filter stays on a reload, a sort and a failed navigation. A
  change of the directory (`flush_clear`) removes it.
- Marks use `view`, so the mark keys act only on the rows that show.
  `marked_entries` and `target_entries` use only the marked rows that
  show. A marked entry that does not show keeps its mark but a command
  does not use it. `marked_stats` (the status bar) still counts it.
- `Action::QuickFilter` (config name `quick_filter`), bound to Ctrl+S.
  `Action::Filter(FilterAction)` and `Keymap::quick_filter()` with
  `Keymap::filter_action(&key)`. `App::handle_filter_action` does the
  work. `handle_input` sends the keys to the filter keymap while the
  active tab has an open filter line. A click on the other panel closes
  the line and keeps the filter.
- `ui::draw_panel` draws the filter line at the left of the bottom
  border: ` Filter: text▏ `. It is accent while open and muted when
  kept. The tab bar uses the width that is left.
- The window mode delivers Ctrl+S (test in `window/keys.rs`).
- The state file does not keep the filter.

Time of the filter for 100,000 names in a release build (ignored test
`panel::tests::filter_100k_timing`): the first key takes about 4 ms. The
next keys take less because they test only the rows that show. The
filter runs in the UI thread. No background task is necessary.
`install_view` adds a copy of 100,000 `u32` values. No benchmark was
run again.

## Open problems

- A long filter text is cut at the right. The text cursor can be out
  of view.
- The status bar counts marked entries that the filter hides.

## Next step

Step 9.4 of milestone 9. In `tuifile-core`, write the multi-rename: the
name patterns, the check of the new names and the rename job with the
order and the temporary names. Read the section "Multi-rename" in
`docs/PLAN.md`. Write integrity tests. Ask the Opus model to review the
rename job. Do not prepare a UAT before the end of the milestone.

## Files to read

- `docs/PLAN.md`: the sections "Multi-rename" and "Integrity of files".
- `crates/tuifile-core/src/ops`: the style of the jobs.
- `docs/glossary.md`: the terms.
