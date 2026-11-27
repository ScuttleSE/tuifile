# Handoff 0067: Refresh of a directory in one step

## Goal

A refresh of the same directory must not change the order of the
list many times. The watcher refresh and Ctrl+R must show the new
list in one step.

## Commits

- `870053e` panel: Show a refreshed directory in one step

## State

`Tab::reload` in `crates/tuifile/src/panel.rs` starts a staged read.
`apply_batch` keeps the batches in the field `staged`. The old list
stays on the screen. `finish_load` calls `finish_staged`:

- A list with fewer than `SYNC_SORT_LIMIT` entries is sorted at once.
- A larger list gets a sort job. The field `staged_sort` keeps the new
  entries until `apply_sort` receives the result.

`swap_in` replaces the entries. The cursor, the marks, the filter and
the row `..` stay. When the cursor entry does not exist, the cursor
stays on the same row. `fail_load` clears the list and shows the error,
as before. The navigation to a different directory does not change.

All checks pass. Three new tests are in `panel.rs`. The release is
`v0.1.50`.

## Open problems

- UAT 17 is open.
- UAT 18 is open.
- A directory that changes all the time gets a refresh each second.
  The user can ask for a longer time in `MAX_WAIT` in
  `crates/tuifile/src/watch.rs`. The user did not ask for it.

## Next step

The user does UAT 17 and UAT 18. Write each problem as a task in the
section "Changes from this UAT" of the UAT document. Fix each problem
in its own commit.

## Files to read

- `docs/uat/17-trash-dir-size-scroll.md`: the open UAT 17.
- `docs/uat/18-refresh-in-one-step.md`: the open UAT 18.
- `crates/tuifile/src/panel.rs`: `reload`, `finish_staged` and `swap_in`.
