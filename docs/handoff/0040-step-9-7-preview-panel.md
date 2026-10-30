# Handoff 0040: Step 9.7, the preview panel

## Goal

Add Alt+Q to `tuifile`. The preview panel replaces the inactive panel
and shows the cursor entry of the active panel. The state file keeps
the state.

## Commits

- `b4c35f1` viewer: Add a byte limit to the file load
- `5f380a9` preview: Add the preview panel on Alt+Q

## State

Step 9.7 is complete. All checks pass. The frame benchmark
`frame100k/draw_200x60` is 478.7 µs before and 476.2 µs after the
change. The benchmark does not draw the preview. UAT 09 is not written.

- `viewer::load_limited(location, limit)` reads a maximum of `limit`
  bytes. `viewer::load` calls it with `MAX_BYTES`.
- `crates/tuifile/src/preview.rs` has the state `Preview`, the enum
  `Body` (empty, file, directory, error) and the function `load`.
  - `Preview::retarget` takes the cursor entry. It compares a key
    (VFS, path, size, time). A new key makes a new generation, clears
    the body and returns the generation. The same key changes nothing.
  - `Preview::accept` drops a result with an old generation, and a
    result after the panel is off.
  - `load` reads a maximum of 1 MiB (`PREVIEW_BYTES`) of a file. A
    directory gives a maximum of 500 names, directories first.
  - A fifo, a socket, a device or a broken link has no read. The header
    shows. The body is empty.
- `App::sync_preview` runs after each input and event, as
  `sync_follow` does. A read starts in a task after 40 ms (`DEBOUNCE`).
  The task of an older entry stops. Alt+Q starts the read at once.
- `ui::draw_preview` draws the preview in `areas.panels[1 - active]`.
  The border is the color of an inactive panel. The title is "Preview".
  Four header lines show the name, the size, the time and the mode.
  The body reuses `text_lines` and `hex_lines`. Lines do not wrap.
  There is no "Loading…" text. The body stays empty until the read ends.
- Mouse: the wheel over the preview gives `Action::PreviewScroll`. Other
  inputs on the preview do nothing. The hidden panel gets no click.
- `Action::PreviewPanel` (name `preview_panel`) is bound to Alt+Q.
  A test in `window/keys.rs` checks the Alt modifier.
- `SavedState::preview_panel` and `StartPlan::preview_panel` have the
  default `false`. A test reads an old state file.
- Tab switches the active panel. The preview moves to the other side.
  The hidden panel keeps its directory, its watcher and its state. F5,
  F6, Ctrl+U, Shift+F2 and Ctrl+Left/Right use that directory as before.
  A test covers the toggle, the move and the mouse.

## Open problems

- The preview has no key to scroll. Only the wheel scrolls.
- A file with one line of up to 1 MiB can make a frame slow.
  The text drawing builds the cells of each visible line.
- The preview ignores the file type of the viewer: no image, PDF or
  Markdown preview. It shows text or hex.
- The Opus review of the earlier job queue change is still open
  (see handoff 0039). This step does not touch the job queue.
- The key bar has no label for Alt+Q.

## Next step

UAT 09. Write `docs/uat/09-search-rename-compare.md` with
`docs/uat/TEMPLATE.md`. Cover Alt+F7 (find), Ctrl+S (filter), Ctrl+M
(multi-rename), Shift+F2 (compare) and Alt+Q (preview panel). Add test
data to `cargo xtask demo-dir` if a test needs it, for example a binary
file and a large text file. Make sure that all checks pass. Write a
handoff. Set the result in `docs/STATUS.md`. Push. Then stop and tell
the user.

## Files to read

- `docs/PLAN.md`: the sections "Search", "Multi-rename", "Directory
  compare" and "Preview panel".
- `docs/uat/TEMPLATE.md` and the latest UAT document.
- `docs/handoff/0039-step-9-6-compare.md`: the open problems.
- `xtask/src/`: the command `demo-dir`.
