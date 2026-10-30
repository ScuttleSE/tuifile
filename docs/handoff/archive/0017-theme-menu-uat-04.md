# Handoff 0017: theme menu and UAT 04

## Goal

Do step 4.4 of milestone 4: the theme menu. Prepare UAT 04.

## Commits

- `855cf28` core: Shorten the TOML error messages
- `a3de91f` app: Add the theme menu

## State

- Alt+T opens the theme menu (`crates/tuifile/src/menu.rs`). The keys
  go through `Keymap::menu`. The mouse can select a theme.
- A move of the selection calls `App::set_theme`. Esc uses the old
  theme again. The state file keeps the theme.
- `ui::draw_theme_menu` draws the menu.
- `docs/PLAN.md` has the section "Theme menu".
- All steps of milestone 4 are complete. `docs/uat/04-config-themes.md`
  has the UAT.

## Open problems

- The window mode was not tested by the agent. The agent tested only
  the terminal mode in tmux.
- The labels of the function key bar do not follow keymap changes.

## Next step

Do UAT 04 with the user. Write each problem as a task in the section
"Changes from this UAT" of `docs/uat/04-config-themes.md`. Fix the
problems. Commit each fix alone.

## Files to read

- `docs/uat/04-config-themes.md`: the UAT.
- `crates/tuifile/src/menu.rs`: the theme menu.
- `crates/tuifile/src/app.rs`: `App::configure`, `handle_menu_action`.
