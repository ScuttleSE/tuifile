# Handoff 0061: milestone 14 is complete

## Goal

Close milestone 14, icons, after the user approved UAT 14.

## Commits

- `8ba7c78` panel: Add Nerd Font icons in front of the names
- `b3ab7fe` docs: Prepare UAT 14 icons
- `26a4ba4` window: Add a built-in Nerd Font for the icons
- `b8fed35` docs: Tell the built-in Nerd Font
- The commit of this handoff: docs: Close milestone 14

## State

- All steps of milestone 14 are complete. UAT 14 is approved.
- The panels and the preview panel show an icon in front of each name.
  `tuifile-core/src/icon.rs` has the tables of icons and colors.
- The window has a built-in Symbols Nerd Font Mono with the MIT
  license. The file is in `crates/tuifile/fonts/`. It is the same file
  as in tuistatus.
- The config key `icons` turns the icons on or off. Without the key,
  the icons are on in window mode and off in terminal mode.
- The plan in `docs/PLAN.md` has no next milestone.

## Open problems

- The terminal viewer, the find results tab and the dialogs have no
  icons.
- The colors of the icons do not change with the theme.

## Next step

No milestone is open. Ask the user for the next task. Add a new
milestone to `docs/PLAN.md` and `docs/STATUS.md` before the work.

## Files to read

- `docs/STATUS.md`: the state of all milestones.
- `docs/PLAN.md`, section "Icons": the behavior.
