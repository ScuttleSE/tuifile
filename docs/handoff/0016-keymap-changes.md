# Handoff 0016: keymap changes

## Goal

Do step 4.3 of milestone 4: the section `[keys]` of the config.

## Commits

- `9fdc11d` keymap: Apply the key changes of the config

## State

- `keymap::parse_chord` parses key names. `Keymap::apply` applies the
  section `[keys]`. The action `none` removes a binding.
- `Action::from_name` gives the actions that the config can use.
- `App::configure` applies the changes and adds the errors to the
  error dialog.
- `docs/PLAN.md` has the section "Keymap changes".

## Open problems

- The labels of the function key bar do not follow the changes.

## Next step

Do step 4.4 of milestone 4: the theme menu. Add an action and a key
for it. Show each theme with a preview. A change of the selection
shows the theme at once. Enter keeps it. Esc goes back to the old
theme. The state file keeps the theme.

## Files to read

- `crates/tuifile/src/app.rs`: `App::set_theme`, `handle_input`.
- `crates/tuifile/src/ui.rs`: `draw_dialog`.
- `crates/tuifile/src/keymap.rs`: the keymaps.
