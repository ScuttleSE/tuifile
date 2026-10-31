# Handoff 0055: reload of the config file

## Goal

The user asked for a reload of the config file after a change. A file
with an error must not replace the current config. A dialog must show
the errors.

## Commits

- `3213105` config: Reload the config file after a change
- The commit of this handoff: docs: Write handoff 0055

## State

- The module `config_watch` of `tuifile` watches the directory of the
  config file. It sends `AppEvent::ConfigChanged` 300 ms after the last
  change.
- `App::read_config` reads the file in a background task with
  `Config::read`. `App::reload_config` checks the new config. It keeps
  the current config when an error occurs and opens the dialog
  "Config errors".
- `App` keeps the applied config in `applied_config`. The association
  editor and the connection menu update it. Thus their writes do not
  start a reload.
- `docs/PLAN.md`, section "Reload of the config", tells the behavior.
- Tests: `config_watch::tests` and `app::tests::reload_*`.

## Open problems

- The reload does not read the theme files again.
- The watcher does not start when the config directory does not exist
  at the start.

## Next step

The user tests the reload. Ask the user for the next task.

## Files to read

- `docs/PLAN.md`: the section "Reload of the config".
