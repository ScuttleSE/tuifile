# Handoff 0027: step 8.2, PDF files

## Goal

Show PDF files in the viewer. Render each page in the background. Add
keys to change the page.

## Commits

- `a242c72` view: Show PDF files page by page
- The commit of this handoff: docs: Write handoff 0027

## State

- The module `crates/tuifile-view/src/load/pdf.rs` loads PDF files. The
  function `classify` gives `Kind::Pdf` when the file starts with
  `%PDF-` and has the extension `pdf`.
- The crate `hayro` 0.8 renders the pages. The license is MIT or
  Apache-2.0. The scale is 150 dpi. The longest side has a maximum of
  4096 pixels.
- A worker thread keeps the parsed document. The load starts the
  worker and waits for the first page. The cancel flag stops the wait.
  The worker stops when the `PdfHandle` ends.
- A page change sends a request to the worker. The worker renders only
  the newest request. The viewer shows the old page until the new page
  is ready. The zoom resets for the new page.
- The page is an `ImageDoc` with the field `pdf`. The image view and
  the zoom keys work without change.
- When `hayro` fails, the worker calls `pdftoppm` on a temporary file.
  `pdfinfo` gives the number of pages. When `pdftoppm` is missing, the
  message is "pdftoppm is not installed. Install poppler-utils to show
  this PDF". The viewer then shows the hex view and the message.
- Keys for a PDF: `n`, Right, PageDown, Space and F5 show the next page.
  `p`, Left, PageUp, Shift+Space and F6 show the previous page. Home
  and End show the first and the last page. The top bar shows
  "Page N of M". The function key bar shows "Next" and "Prev".
- Tests cover the page index logic, the classification, the render of a
  generated PDF with three pages and the `pdftoppm` fallback.
- The user did not see a PDF in the window yet. UAT 08 includes it.

## Open problems

- `hayro` does not open encrypted PDF files. The fallback calls
  `pdftoppm`, which also needs a password.
- A page change renders again. The viewer does not cache pages.
- The viewer reads the whole PDF file into memory. The limit is 256 MiB.
- The viewer does not show the text of a PDF. Search does not work.
- The open problems of handoff 0026 stay open.

## Next step

Do step 8.3 of milestone 8. Show audio tags and cover art with `lofty`.
Show fonts with sample text and `ab_glyph`. The step is complete when
all checks pass and tests cover the new code.

## Files to read

- `docs/PLAN.md`: the section "Viewer".
- `crates/tuifile-view/src/load/mod.rs`: the content types and `load`.
- `crates/tuifile-view/src/load/pdf.rs`: an example of a new file type.
- `crates/tuifile-view/src/app.rs`: the keys and the state.
