# Handoff 0042: UAT 09, change 1, the result tab

## Goal

Do change 1 of UAT 09. The results of a search show in a new tab of the
inactive panel, as in Double Commander. The result window goes away.

## Commits

- `1c9e1e7` docs: Write the results of UAT 09
- `271d0ee` core: Add the search VFS for result tabs
- `981d124` find: Show the search results in a result tab
- The commit "docs: Write handoff 0042 and the tests of change 1"
  follows them.

## State

All checks pass. A smoke test in tmux found 5 results in a result tab
and copied one result with F5.

The design:

- `tuifile_core::vfs::SearchVfs` keeps the relative paths of the
  results, the state, the errors and the stop flag. Its identity is
  `search:N`. `Vfs::search()` gives it. `is_local()` is true.
- `Location::join` and `Location::parent` of a result location give
  local locations. Thus `location.join(name)` is the real path, and
  `..` goes to the start directory.
- `SearchVfs::read_snapshot` copies the list in the calling thread.
  Then a blocking task reads the metadata of each result again and
  drops the missing results. `App::spawn_read` calls it in the UI
  thread. Thus a new read and the live batches do not give duplicates.
- `App::start_find` checks the pattern, opens the tab and makes that
  panel active. The search thread makes the entries (`hit_entry`) and
  sends `AppEvent::Find { search, update: FindUpdate }`.
  `App::apply_find` adds new results to each tab where
  `load_location()` is the search.
- `Action::StopSearch` (Esc, `stop_search`) stops the search of the
  active result tab. `App::stop_unseen_searches` runs after each input
  and stops each search that no tab shows.
- Refusals: `App::refuse_result_tab` for F5 and F6 to a result tab,
  F7, Ctrl+V, Ctrl+M and Shift+F2. Alt+F5 refuses two sources with the
  same file name (`duplicate_name`).
- Shift+F6 shows the file name. `with_file_name` keeps the real
  directory. The new relative path goes into the search list.
- `Tab::mark_matching` uses the last component of the name.
  `Tab::record_history` compares the full location.
- `Entry::with_hidden` clears the hidden flag of results.
  `extension_of` uses only the last component.

Integrity review (Opus): the job queue and the copy engine did not
change. The jobs get full paths. The copy plan uses `file_name()` for
the target. The app test
`result_tab_copy_delete_and_rename_use_the_real_paths` checks three
rules. Two results with the same file name give a conflict and no
overwrite. Shift+F8 on a link deletes only the link. A rename stays in
the real directory.

## Open problems

- The watcher of a result tab sees only the start directory.
- A rename while the search runs can show an entry two times.
- The Opus review of `JobSpec::Compare` from handoffs 0039 and 0040 is
  still open.

## Next step

Wait for the user to do the tests R1 to R11 in
`docs/uat/09-search-rename-compare.md`. Fix each new problem in its own
commit. When the user approves, set the UAT result to "Approved" and
milestone 9 to Complete in `docs/STATUS.md`.

## Files to read

- `docs/uat/09-search-rename-compare.md`: the tests and the results.
- `docs/PLAN.md`: the section "Find files".
- `crates/tuifile-core/src/vfs/search.rs`: the search VFS.
