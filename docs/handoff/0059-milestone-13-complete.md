# Handoff 0059: milestone 13 is complete

## Goal

Close milestone 13, drag and drop, after the user approved UAT 13.

## Commits

- `323a6b6` app: Read typed file URIs in the command line as a drop
- The commit of this handoff: docs: Close milestone 13

## State

- All steps of milestone 13 are complete. UAT 13 is approved.
- In window mode, the user can drag entries to other programs, drop
  files on a panel and drag entries between the panels.
- In terminal mode, the user can drag entries between the panels. A
  paste of paths from a drop is a drop. Terminator types the URIs of a
  drop and does not paste them. Then Enter on a command line with only
  `file://` URIs is a drop.
- After a drop on a terminal, the keyboard focus stays in the source
  program. The user must click the terminal before Enter.
- The plan in `docs/PLAN.md` has no next milestone.

## Open problems

- During a drop from a different program, Shift has no effect. The
  window of tuifile does not have the keyboard focus.
- `window/dnd.rs` has `unsafe` code for the raw Wayland pointers.

## Next step

No milestone is open. Ask the user for the next task. Add a new
milestone to `docs/PLAN.md` and `docs/STATUS.md` before the work.

## Files to read

- `docs/STATUS.md`: the state of all milestones.
- `docs/PLAN.md`, section "Drag and drop": the behavior.
