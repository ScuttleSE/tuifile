# Handoff 0014: core themes

## Goal

Plan milestone 4. Do step 4.1: the theme types, the eight built-in
themes and the theme TOML files in `tuifile-core`.

## Commits

- `553a886` docs: Write the steps of milestone 4
- `c977f0d` core: Add the built-in themes and the theme files

## State

- `docs/STATUS.md` has the steps of milestone 4.
- `crates/tuifile-core/src/theme.rs` has `Rgb`, `Theme` and
  `ThemeError`. `Theme::builtin` gives the eight themes of the plan.
  `Theme::parse` reads a theme file. `load_user_themes` reads a
  directory of theme files and keeps one message for each bad file.
- A theme file can set `base`. The base theme gives the missing colors.
  `docs/PLAN.md`, section "Themes", gives the format.
- `crates/tuifile/src/theme.rs` makes its ratatui colors from the core
  theme. The program still uses only `phosphor`.

## Open problems

- The program does not read the theme directory yet. Step 4.2 or 4.4
  must call `load_user_themes` before the first frame or in a
  background task.
- The window mode (`window/mod.rs`) reads the background one time at
  the start. A change of theme must also change the window palette.

## Next step

Do step 4.2 of milestone 4: the config file
`~/.config/tuifile/config.toml`. Put the config types in
`tuifile-core`. Include the theme name, the list of graphical editors
and the list of terminal emulators. Use the config in
`crates/tuifile/src/external.rs`. Show the errors of the config in a
dialog at the start. Write tests for the parse and the defaults.
Document the format in `docs/PLAN.md`.

## Files to read

- `docs/PLAN.md`: the sections "Themes" and "Keymap".
- `crates/tuifile-core/src/theme.rs`: the theme types.
- `crates/tuifile/src/external.rs`: the editor and terminal lists.
- `crates/tuifile/src/state.rs`: the XDG paths and the TOML code.
- `crates/tuifile/src/main.rs`: the start of the program.
