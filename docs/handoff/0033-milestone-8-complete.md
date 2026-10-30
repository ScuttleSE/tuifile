# Handoff 0033: milestone 8 complete

## Goal

Record the approval of UAT 08. Milestone 8 is complete.

## Commits

- `d3308ab` docs: Write UAT 08 and handoff 0032
- The commit of this handoff: docs: Approve UAT 08 and write handoff 0033

## State

- The user approved UAT 08 with no problems. The TUI passes.
- The viewer shows Markdown, formatted JSON, TOML and YAML, PDF, audio,
  fonts and video. Previewers from the config operate.
- Large text files use a memory map and a line index. The search
  operates in a worker thread. Images use the EXIF orientation.
- The loader is in `crates/tuifile-view/src/load/`. Each file type has
  one module. `load/tool.rs` runs external tools with a time limit.
- Handoffs 0029 to 0032 tell the details of steps 8.4 to 8.6 and the UAT.

## Open problems

- The search in a large file can take some seconds. No key stops it.
- A truncation of a mapped file by another program can cause SIGBUS.
- The format of TOML and YAML removes the comments.
- The viewer shows woff and woff2 files in the hex view.
- The viewer does not show errors of `[[preview]]`. The log has them.
- The known limits in `docs/uat/08-viewer-2.md` stay open.

## Next step

Start milestone 9. Read the section "Milestones" in `docs/PLAN.md`.
Milestone 9 adds the search with `nucleo`, multi-rename, the directory
compare and the preview panel. Write all steps of milestone 9 in
`docs/STATUS.md`. Then do the first step.

## Files to read

- `docs/PLAN.md`: the sections "Milestones", "Keymap" and "Integrity
  of files".
- `docs/STATUS.md`: the steps of the previous milestones.
- `docs/uat/08-viewer-2.md`: the known limits of the viewer.
