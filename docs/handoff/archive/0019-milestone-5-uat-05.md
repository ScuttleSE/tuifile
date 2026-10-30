# Handoff 0019: milestone 5 and UAT 05

## Goal

Do all steps of milestone 5. Prepare UAT 05.

## Commits

- `ef15a52` app: Open a file with xdg-open on Enter
- `74c86bc` config: Add the file associations of the section [open]
- `2eb0022` panel: Add tabs
- `0224f95` app: Swap the panels and open a directory in the other panel
- `92a7efd` app: Add the history of each tab and the hotlist
- The commit of this handoff: docs: Prepare UAT 05 and write handoff 0019

## State

- Enter and a double click on a file open the file. The section
  `[open]` of the config comes first, then `xdg-open`.
  `Programs::open_argv` in `crates/tuifile/src/external.rs` selects
  the command. A command that is not a graphical program runs in a
  terminal.
- `Panel` in `crates/tuifile/src/panel.rs` has a list of tabs. The
  generation number of a read is unique in the process. The messages
  `DirBatch`, `DirDone`, `DirError` and `SortDone` have no panel
  index. `App::tab_by_generation` finds the tab.
- A tab reads its directory again when it becomes the active tab.
- Each tab has a history. `Tab::begin_history` moves in it.
- `DirMenu` in `crates/tuifile/src/menu.rs` is the history menu and
  the hotlist menu. It uses the selection code of the theme menu.
- The state file keeps the tabs and the hotlist.

## Open problems

- A click on the tab bar does nothing.
- The labels of the function key bar do not follow keymap changes.
- The hotlist keeps only local paths.

## Next step

Wait for the result of UAT 05 from the user. Write each problem as a
task in `docs/uat/05-tabs-hotlist-open.md`. Fix the problems. When the
user approves, set milestone 5 to "Complete".

## Files to read

- `docs/uat/05-tabs-hotlist-open.md`: the tests and the results.
- `docs/PLAN.md`: the sections "Keymap", "Tabs", "History and
  hotlist" and "File associations".
