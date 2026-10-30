# Handoff 0013: UAT 03 and the end of milestone 3

## Goal

Do UAT 03 with the user. Fix the problems. Complete milestone 3.

## Commits

- `9fe77c2` docs: Record the changes from UAT 03
- `ea16883` app: Start a graphical editor without a terminal
- `bf03651` panel: Mark entries with a drag of the right button
- `d6e8855` app: Open the file in the last VS Code window
- `b378148` docs: Record the results of the UAT 03 retests

## State

- Milestone 3 is complete. The user approved UAT 03.
- A drag with the right button marks or unmarks many entries.
- Known graphical editors start without a terminal. The VS Code
  family gets the option `-r`.
- The user accepts the four decisions in the section "Other notes" of
  `docs/uat/03-viewer-command-line.md`.

## Open problems

- The command line has no history. Milestone 5 adds it.
- The terminal viewer shows only UTF-8.
- A drag with the right button does not scroll the list.
- The list of graphical editors is fixed. Milestone 4 can put it in
  the config.
- The open problems of `docs/handoff/archive/0006-file-operations.md`
  stay.

## Next step

Start milestone 4: the config, the keymap changes, all themes and a
theme menu. Write the steps of milestone 4 in `docs/STATUS.md`. Then
do the first step.

## Files to read

- `docs/PLAN.md`: the sections "Themes", "Keymap" and "Milestones".
- `crates/tuifile/src/keymap.rs`: the keymaps.
- `crates/tuifile/src/theme.rs`: the phosphor theme.
- `crates/tuifile/src/external.rs`: the editor and terminal lists.
