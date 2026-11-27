# Handoff 0069: Plan milestones 15 to 20

## Goal

Compare tuifile with Double Commander and lsd. Select the features for
the next milestones with the user.

## Commits

- `docs: Add backlog with stash and size unit features`
- `docs: Approve backlog features for the next milestones`
- `docs: Add job queue part 2 and lsd style to backlog`
- `docs: Plan milestones 15 to 20 from the backlog`
- `docs: Start milestone 15 and close UAT 17 and UAT 19` (this commit)

## State

The code did not change. `docs/BACKLOG.md` lists the approved features,
the rejected features and the features for later. `docs/PLAN.md` lists
milestones 15 to 20. `docs/STATUS.md` gives the steps of milestone 15.

The user approved UAT 17 and UAT 19. The user moved UAT 18 to the time
after milestone 20.

## Open problems

- The multi-rename counter fields do not get a cursor on a click. This
  problem comes from handoff 0068.
- In terminal mode without Wayland, a copy to the clipboard shows an
  error. This problem comes from handoff 0068.

## Next step

Step 15.1: add the key `size_base` to the config. The values are 1000
and 1024. The default is 1024. The units are K, M and G for the two
bases. The panels, the status bar, the dialogs and the job progress use
the setting. The function `human_size` in `crates/tuifile/src/ui.rs`
formats sizes now. The viewer has its own function `format_size` in
`crates/tuifile-view/src/load/mod.rs`. Move the format to
`tuifile-core` so that the two programs use the same code. Add tests
for the two bases. Document the key in `docs/PLAN.md`.

The step is complete when all checks pass and the commit is pushed.

## Files to read

- `docs/BACKLOG.md`: the content of milestones 15 to 20.
- `docs/STATUS.md`: the steps of milestone 15.
- `docs/PLAN.md`: the section about the config.
