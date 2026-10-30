# Handoff 0026: step 8.1, Markdown and formatted text

## Goal

Start milestone 8. Show Markdown files rendered. Show JSON, TOML and
YAML files formatted. Split the loader into one module for each file
type.

## Commits

- `72a614b` docs: Add the steps of milestone 8
- `bb7cb08` view: Split the loader into one module for each file type
- `c110185` view: Show Markdown files rendered
- `5daf25e` view: Format JSON, TOML and YAML files
- The commit of this handoff: docs: Write handoff 0026

## State

- The loader is in `crates/tuifile-view/src/load/`. The file `mod.rs`
  has the shared types, `classify` and `load`. The modules `text.rs`,
  `images.rs`, `hex.rs` and `list.rs` load each file type.
- `Content::Markdown` keeps the source text. `egui_commonmark` shows it
  with the colors of the theme. The key `M` or F5 changes between the
  rendered view and the source view. Search operates only in the
  source view.
- The viewer formats JSON, TOML and YAML files. The top bar shows, for
  example, "JSON (formatted)". When the parse fails, the viewer shows
  the original text and a note. The viewer does not format files of
  8 MiB or more.
- New crates: `egui_commonmark` 0.26 and `serde_yaml_ng` 0.10. The
  licenses are MIT or Apache-2.0.
- The user did not see the rendered Markdown yet. UAT 08 includes it.

## Open problems

- The format of TOML and YAML removes the comments.
- A YAML file with more than one document shows as not valid.
- Code blocks in Markdown do not use the syntax colors.
- Relative image links in Markdown do not show.
- The open problems of handoff 0025 stay open.

## Next step

Do step 8.2 of milestone 8. Show PDF files with `hayro`. Use
`pdftoppm` when `hayro` cannot show a page. Add keys for the next page
and the previous page. Load each page in the background thread. The
step is complete when all checks pass and tests cover the page logic.

## Files to read

- `docs/PLAN.md`: the section "Viewer".
- `crates/tuifile-view/src/load/mod.rs`: the content types.
- `crates/tuifile-view/src/load/images.rs`: the image load.
- `crates/tuifile-view/src/app.rs`: the keys and the state.
