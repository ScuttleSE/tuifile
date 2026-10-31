# Handoff 0062: Issue 2, the menu bar and the settings

## Goal

Do the requests of issue 2 on Gitea: set the editor, more icons and a
quick access to the settings. The user also asked for a menu bar that
Esc opens.

## Commits

- `9b05466` panel: Keep the cursor row after a delete (issue 1)
- `249dcd5` icon: Add icons and the config section file_icons
- `bd2544c` app: Add the action edit_config
- `88ff007` docs: Add the configuration to the README
- `7ffe5d9` ui: Add a menu bar

## State

- The key `editor` of the config sets the editor. The README tells it.
- The icon table has more extensions, for example `m4b`. The config
  section `[file_icons]` gives an icon kind or an extension to an
  extension.
- The action `edit_config` makes the config file with examples when it
  does not exist. Then it opens the file in the editor.
- The menu bar is on the first row. The module is
  `crates/tuifile/src/menubar.rs`. Esc in the panels opens it. When a
  search runs, Esc stops the search first.
- All checks pass.

## Open problems

- The association editor has no action. Thus the menu Configuration
  does not show it. It opens only from the menu "Open with".
- The menu Help has only "About tuifile". The program has no help
  screen for the keys.
- The full-screen terminal viewer does not show the menu bar.
- The release token can now change issues. The user can make a
  different token for issues.

## Next step

UAT 15. The user does the tests in `docs/uat/15-issue-2-settings.md`.
Write each problem as a task in that document. Fix each problem in its
own commit. When the user approves, set the result to "Approved".

## Files to read

- `docs/uat/15-issue-2-settings.md`: the tests.
- `crates/tuifile/src/menubar.rs`: the menus and their state.
- `docs/PLAN.md`: the sections "Menu bar", "Config" and "Icons".
