# Handoff 0063: UAT 15 is approved

## Goal

Do UAT 15 for issue 2. Fix the problems that the user finds.

## Commits

- `65ca2c5` window: Keep each glyph that is not ASCII on its cell

## State

- The user approved UAT 15. Issue 1 and issue 2 on Gitea are closed.
- The menu bar, the action `edit_config`, the section `[file_icons]`
  and the new icons operate. Handoff 0062 tells the details.
- Change C1: in window mode, each symbol that is not ASCII is a run of
  its own. Thus the icons from the fallback font do not move the text
  after them. The columns align with the open menu bar and without it.
- All checks pass. The latest release is `v0.1.31`.

## Open problems

- The association editor has no action. Thus the menu Configuration
  does not show it.
- The menu Help has only "About tuifile". The program has no help
  screen for the keys.
- The full-screen terminal viewer does not show the menu bar.
- The window now draws more runs in each row. No benchmark measures
  the paint time. The user saw no decrease of the speed.
- The release token can change issues. The user can make a different
  token for issues.

## Next step

No step is open. Read the open issues on Gitea with the API:
`https://git.hemmalab.se/api/v1/repos/scuttle/tuifile/issues?state=open`.
The token is in `~/.config/tuifile/release-token`. Do not show the
token. Ask the user which issue to do. A small next step is an action
for the association editor in the menu Configuration.

## Files to read

- `docs/handoff/0062-issue-2-menu-bar.md`: the work on issue 2.
- `docs/uat/15-issue-2-settings.md`: the tests and change C1.
- `crates/tuifile/src/menubar.rs`: the menus.
- `crates/tuifile/src/window/paint.rs`: the runs of the window.
