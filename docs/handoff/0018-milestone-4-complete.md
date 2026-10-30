# Handoff 0018: the end of milestone 4

## Goal

Record the result of UAT 04. Add the file associations to the plan.

## Commits

- `305bac0` docs: Approve UAT 04 and complete milestone 4
- The commit of this handoff: docs: Add the file associations to milestone 5

## State

- Milestone 4 is complete. The user approved UAT 04 with no problems.
- The user selected to add the file associations to milestone 5.
  `docs/PLAN.md` has the new section "File associations".
- Enter on a file does nothing now. `Tab::open_target` in
  `crates/tuifile/src/panel.rs` gives `None` for a file.

## Open problems

- The labels of the function key bar do not follow keymap changes.
- The menu "open with" stays in milestone 7.

## Next step

Start milestone 5. Read the sections "Keymap", "File associations"
and "Milestones" in `docs/PLAN.md`. Write all steps of milestone 5 in
`docs/STATUS.md`. Include the two steps of the file associations. Then do the first
step.

## Files to read

- `docs/PLAN.md`: the sections "Keymap", "Config" and "File
  associations".
- `crates/tuifile/src/panel.rs`: panels, tabs and `open_target`.
- `crates/tuifile/src/external.rs`: `Programs` and the editor start.
- `crates/tuifile/src/app.rs`: `App::configure` and `spawn_external`.
