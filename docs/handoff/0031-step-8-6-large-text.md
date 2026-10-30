# Handoff 0031: step 8.6, large text

## Goal

Read large text files with a memory map and a line index. Run the
search in a background thread. Use the EXIF orientation of images. Fix
the hex view of a previewer.

## Commits

- `11f1f81` view: Map large text files and index their lines
- `a28fec3` view: Run the search in a worker thread
- `1044194` view: Apply the EXIF orientation to images
- `c966241` view: Show the file bytes in the hex view of a previewer
- The commit of this handoff: docs: Write handoff 0031

## State

- `LARGE_TEXT` in `load/mod.rs` is 16 MiB. A local text file above
  this size is a memory map (`memmap2`). Some files keep the old path.
  The old path reads the file into memory with the limit `MAX_TEXT`.
  These files are Markdown, JSON, TOML and YAML files and files in
  archives. Files with a BOM of another encoding or with a legacy
  encoding also keep it.
- `LineSource` in `load/text.rs` gives the lines. It holds the text or
  the map and the index of the line starts. A clone shares the data.
  `line` decodes a line as UTF-8 with the replacement character.
  `line_clip` gives a limited part of a line for the drawing.
- `TextDoc` has `source`, `spans`, `max_cols` and `large`. `text()`
  gives the full text. The index build checks the cancel flag.
- A large file has no syntax colors and no wrap. The note says "Large
  file: no syntax colors, no wrap." The view ignores the wrap key for
  such a file. The hex view shows the first `MAX_HEX` bytes.
- Measured open time of a 52 MB file with mixed line ends in release:
  about 21 ms (file in the page cache). It includes the map and the
  index of 1.8 million lines.
- `search.rs` has `Job`. It runs `find_forward` or `find_backward` in a
  thread named `search`. The functions check a cancel flag every 512
  lines. A new search, a new file and the Clear message cancel the old
  search. The thread sends the result through a channel and requests a
  repaint. The bottom bar shows "Searching…". `ViewerApp::poll_search`
  takes the result.
- `images.rs` has `read_orientation` and `apply_orientation`. The
  decode of JPEG, TIFF and WebP images applies them before the
  reduction of a large image. The width and height are the values after
  the turn.
- `preview::load` reads the first bytes of the file for the hex view.
- Tests cover the index. They use mixed line ends, no final newline,
  a BOM, bad bytes and a cancel.
- Other tests cover a 50 MB file and the search job. They also cover
  the eight orientations, a JPEG with a tag and the hex of a
  previewer.

## Open problems

- A program that cuts a mapped file while the viewer shows it can stop
  the viewer (SIGBUS). This is a known limit of memory maps.
- A large file with a legacy encoding or UTF-16 is read with the
  limit of 64 MiB. It has colors and wrap.
- The index uses 8 bytes for each line. A file of 1 GiB that has
  only newlines needs 8 GiB. There is no limit yet.
- `max_cols` of a large file is an upper limit from the byte length.
- `matches_in_line` makes a vector for each line. The search in a
  50 MB file takes seconds. The user cannot cancel it with a key.
- The EXIF panel still shows the Orientation field. WebP files show no
  EXIF fields.
- The user did not see the new behavior in the window yet. UAT 08
  includes it.
- The open problems of handoffs 0026 to 0030 stay open, except the hex
  view of a previewer.

## Next step

Prepare UAT 08 for milestone 8. Write `docs/uat/08-viewer-2.md` from
`docs/uat/TEMPLATE.md`. Include tests for Markdown, structured text,
PDF, audio, fonts, video, previewers, a large text file, the search in
a large file and a rotated photo. Add test data to `cargo xtask
demo-dir` where it is necessary (for example a 50 MB text file and a
JPEG with an Orientation tag). Make sure that all checks pass. Write a
handoff and tell the user that the UAT is ready. Do not start the next
step.

## Files to read

- `docs/PLAN.md`: the sections "Viewer" and "Speed and response".
- `docs/uat/TEMPLATE.md` and `docs/uat/07-viewer.md`: the format.
- `xtask/src/`: the command `demo-dir`.
- `crates/tuifile-view/src/load/text.rs`: `LineSource`.
- `crates/tuifile-view/src/search.rs`: `Job`.
