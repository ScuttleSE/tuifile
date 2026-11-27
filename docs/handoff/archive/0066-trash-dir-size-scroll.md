# Handoff 0066: The key trash, directory sizes and long names

## Goal

Do three requests of the user:

- A config key that makes F8 delete permanently.
- Space on a directory shows the total size in place of `<DIR>`.
- The pointer on a long name scrolls the full name in place.

## Commits

- `0adc31b` config: Add the key trash to make F8 delete permanently
- `51d651b` panel: Show the size of a directory after a mark
- `6f73915` panel: Scroll a long name under the pointer
- `f107403` panel: Calculate the directory size only with Space

## State

- `tuifile-core`: the key `trash` in the config. The module
  `dir_size` adds the sizes of the files of a tree. It does not follow
  links.
- `tuifile`: with `trash = false`, the action `trash` opens the delete
  dialog. The confirmation dialog shows each time.
- `tuifile`: `toggle_mark_size` (Space) on a local directory starts a background
  task. The event `DirSize` gives the size to the tab. The tab forgets
  the sizes when its location changes.
- `tuifile`: `MouseKind::Move` from the terminal and the window. The
  field `App::hover` keeps the row under the pointer. The event loop
  draws each `MARQUEE_STEP` while the name is too long.
- All checks pass.

## Open problems

- The marked size in the status bar does not include the calculated
  directory sizes.
- A right click mark does not calculate the size.
- The hover row is a row number. A scroll of the list does not change
  it.
- The open problems of handoff 0065 continue.

## Next step

UAT 17. Wait for the result of the user.

## Files to read

- `docs/uat/17-trash-dir-size-scroll.md`: the tests.
- `crates/tuifile/src/ui.rs`: `scroll_text` and `name_overflows`.
- `crates/tuifile-core/src/dir_size.rs`: the walk.
