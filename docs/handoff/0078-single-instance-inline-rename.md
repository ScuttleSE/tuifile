# Handoff 0078: Command line, single-instance mode and inline rename

## Goal

Milestone 20: the command line options for the start paths, the
single-instance mode and the inline rename (Gitea issue 3). Then
prepare UAT 25.

## Commits

- `454df7e` docs: Design the command line, single instance and inline rename
- `99ff276` core: Add the instance socket of the single-instance mode
- `ba302af` tuifile: Add start path options and the single-instance mode
- `16521a4` panel: Add the inline rename
- `ab18abf` test: Remove the Git variables in the Git tests
- docs: Add UAT 25 and handoff 0078 for milestone 20

## State

`tuifile-core/src/instance.rs` has the request, the placement of the
paths, the send and the server. `crates/tuifile/src/cli.rs` parses the
command line. `App::open_paths` opens the paths of the command line
and of the instance socket. Each tuifile listens on the instance
socket when no other tuifile has it. The config key is
`single_instance`.

The inline rename keeps a rename dialog that does not open. It uses
the text input, the keys and the confirm code of the dialog.
`Keymap::inline_rename` gives its keys. The action `rename_dialog`
opens the old dialog.

The Git tests ran `git init` with the `GIT_DIR` of the hook. This set
`core.bare = true` in the repository of the project. Commit `ab18abf`
fixes the tests.

## Open problems

- A Wayland window cannot come to the front after a request.
- Two starts at the same time can both start as a new tuifile.
- The start with a path no longer makes the left panel active. The
  path goes to the saved active panel. `docs/PLAN.md` tells this.
- No test draws the inline rename in the lsd style or on a remote VFS.
- The questions Q1 and Q2 in UAT 25.

## Next step

Do UAT 25 with the user. Write the problems in the section "Changes
from this UAT". Fix them. Then do UAT 18.

## Files to read

- `docs/uat/25-single-instance-inline-rename.md`: the tests.
- `docs/PLAN.md`: the sections "Command line and single-instance mode"
  and "Inline rename".
