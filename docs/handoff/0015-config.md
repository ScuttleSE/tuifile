# Handoff 0015: the config file

## Goal

Do step 4.2 of milestone 4: the config file and its use at the start.

## Commits

- `d6d5a47` core: Add the config file and the settings
- `b6120b8` app: Use the config and the saved theme at the start

## State

- `crates/tuifile-core/src/config.rs` has `Config`, `Settings` and
  `config_dir`. `Settings::load` reads the config and the user themes.
- `main.rs` reads the settings before the first frame. `App::configure`
  sets the theme, the external programs and shows a dialog for errors.
- `external::Programs` has the editor, the graphical editors and the
  terminals from the config.
- The state file keeps the theme name. The config `theme` has priority.
- Window mode gets the theme background through `App::theme_listener`.
- `docs/PLAN.md` has the section "Config".

## Open problems

- The section `[keys]` is parsed but not used. Step 4.3 uses it.

## Next step

Do step 4.3 of milestone 4: apply the section `[keys]` of the config to
the main keymap. Parse key names such as `ctrl+h` and `shift+f6`. Give
each action a name. The value `none` removes a binding. Show bad keys
in the error dialog of `App::configure`.

## Files to read

- `crates/tuifile/src/keymap.rs`: the keymaps.
- `crates/tuifile/src/action.rs`: the actions.
- `crates/tuifile/src/app.rs`: `App::configure`.
