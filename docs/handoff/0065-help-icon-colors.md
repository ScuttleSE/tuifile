# Handoff 0065: The help screen and the icon colors

## Goal

Add a help screen for the keys. Make the icon colors follow the theme.
The user tested `font_size` and approved it.

## Commits

- `aee2f9e` ui: Add a help screen for the keys
- `a31b104` theme: Make the icon colors follow the theme

## State

- `tuifile`: the action `show_help`. F1 and the menu Help, "Keys",
  open the help screen. The module `help` builds the rows from the
  loaded keymaps. Each action has a description. Typed text filters
  the rows. Esc, F1 and F10 close the screen.
- `tuifile-core`: each icon has an icon group or the color of the
  name. The theme gives the color of each group from its palette. A
  theme file can change a group color in the table `[icon_colors]`.
- All checks pass.

## Open problems

- Only the main keymap reads changes from the config. Thus the other
  groups of the help screen show the default keys.
- The terminal viewer has no F1 key.
- In the themes `phosphor` and `matrix`, the groups `code` and `shell`
  have the same color.
- `[file_icons]` cannot set a color.
- Backlog: the full-screen terminal viewer does not show the menu bar.
- Backlog: a check that warns when a key of the config is in the wrong
  section.
- The open problems of handoff 0063 continue.

## Next step

UAT 16. The user does the tests in `docs/uat/16-help-icon-colors.md`.
Write each problem as a task in the UAT document. Fix each problem in
a separate commit.

## Files to read

- `docs/uat/16-help-icon-colors.md`: the tests.
- `crates/tuifile/src/help.rs`: the help screen.
- `crates/tuifile-core/src/icon.rs`: the icon groups.
- `crates/tuifile-core/src/theme.rs`: the group colors.
