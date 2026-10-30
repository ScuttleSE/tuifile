# Handoff 0030: step 8.5, previewers

## Goal

Add previewers from the config. A pattern gives a command. The viewer
shows the text or image output. A time limit stops the command.

## Commits

- `8c6a893` config: Add the previewers of the viewer
- `35439f4` view: Use the previewers of the config
- The commit of the PLAN.md and glossary change: docs: Describe the
  previewers of the config
- The commit of this handoff: docs: Write handoff 0030

## State

- `crates/tuifile-core/src/config.rs` has `Preview`, `PreviewOutput`
  and the field `Config::preview`. The key is `[[preview]]` with
  `pattern`, `command`, `output` (`text` by default, or `image`) and
  `timeout` (10 s by default, 1 to 3600).
- `Config::parse` checks each entry. A bad pattern, an empty command, a
  quote that is not closed or a bad timeout gives an error that starts
  with `[[preview]] "<pattern>"`. `Config::previewer_for` gives the
  first match.
- `pattern_set` moved from `tuifile` to `tuifile-core`. `tuifile`
  re-exports it.
- `split_command` splits a command line in words with quotes and no
  shell. `Preview::argv` replaces `%f` with the path and `%%` with `%`.
  The path stays one argument. Without `%f`, the path is the last
  argument. This is the rule of `[open]`. `[open]` still uses
  `split_whitespace` and has no quotes.
- `crates/tuifile-view/src/load/preview.rs` runs the previewer with
  `run_with_timeout`. `load::load` calls it after the directory check
  and before the archive check. On an error, `load_file` gives the
  built-in preview and a note with the command and the problem.
- `load::Options` is no longer `Copy`. It has `previewers`. The loader
  thread reads the config for each load with `preview::configured`.
  A config error goes to the log only.
- A file in an archive goes to a temporary file through `video::spill`
  (limit 512 MiB). `MAX_OUTPUT` of `tool.rs` is 64 MiB now.
- The top bar shows `preview, <encoding>: <command>` or
  `preview image WxH: <command>`.
- Tests in the core cover the parse, the defaults, the errors, the
  order of the match and the argv with odd names.
- Tests in the viewer cover the ANSI strip and the priority of a
  previewer. They also cover the timeout, the missing tool, the exit
  code, the image output and a file in a zip archive.

## Open problems

- The hex view (H) shows the output of the previewer, not the file.
- The viewer does not show the config errors of `[[preview]]`. The
  log has them. The TUI dialog shows them at the start of `tuifile`.
- The viewer converts no SGR colors. It removes them.
- `[open]` does not understand quotes or `%f`.
- The user did not see a previewer in the window yet. UAT 08 includes
  it.
- The open problems of handoffs 0026 to 0029 stay open.

## Next step

Do step 8.6 of milestone 8. In `tuifile-view`, read large text files
with `memmap2` and a line index. Run the search in a background thread.
Use the EXIF orientation of images. The step is complete when all checks
pass and tests cover the new code.

## Files to read

- `docs/PLAN.md`: the section "Viewer".
- `crates/tuifile-view/src/load/text.rs`: the text document and the
  decoding.
- `crates/tuifile-view/src/load/mod.rs`: the loader and its limits.
- `crates/tuifile-view/src/search.rs`: the search.
- `crates/tuifile-view/src/load/images.rs`: the image decoding and EXIF.
