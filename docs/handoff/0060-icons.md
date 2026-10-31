# Handoff 0060: icons

## Goal

Add icons from a Nerd Font in front of the names. This is step 14.1
of milestone 14.

## Commits

- `8ba7c78` panel: Add Nerd Font icons in front of the names
- The commit of this handoff: docs: Prepare UAT 14 icons

## State

- `tuifile-core/src/icon.rs` has the tables of icons and colors. The
  function `for_entry` selects the icon of an entry.
- The config key `icons` is `true`, `false` or missing. A missing key
  shows the icons only in window mode with a Nerd Font.
- `window/fonts.rs` finds a Nerd Font and puts it after the main font.
- `ui.rs` draws the icon in `row_line` and in the preview panel.
- The agent did not see the icons in a window. No Nerd Font was
  installed on the computer of the agent.

## Open problems

- The terminal viewer, the find results tab and the dialogs have no
  icons.
- The colors of the icons do not change with the theme.

## Next step

UAT 14. The user does the tests in `docs/uat/14-icons.md`. Write each
problem as a task in the UAT document. Fix each problem in its own
commit.

## Files to read

- `docs/uat/14-icons.md`: the tests.
- `docs/PLAN.md`, section "Icons": the behavior.
- `crates/tuifile-core/src/icon.rs`: the tables.
