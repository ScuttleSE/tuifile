# Handoff 0056: start of milestone 13

## Goal

The user asked for drag and drop to tuifile and from tuifile. This
step corrects the documents and records milestone 13.

## Commits

- The commit of this handoff: docs: Start milestone 13 drag and drop

## State

- `README.md`, `AGENTS.md` and `docs/PLAN.md` said that tuifile is a
  terminal file manager. This was not correct. The default is window
  mode. The documents now tell this.
- `docs/PLAN.md` has milestone 13 in the section "Milestones".
- `docs/STATUS.md` has the steps of milestone 13 and the rules that
  the user selected.
- The code did not change.

## Open problems

- winit 0.30.13 has no drag and drop on Wayland. Only the X11 backend
  sends `DroppedFile`. Thus egui gives no dropped files in window mode.
- tuifile must bind `wl_data_device_manager` on the Wayland connection
  of winit. Use `raw-window-handle` to get the `wl_display` and the
  `wl_surface`. Use `wayland-client` with `Backend::from_foreign_display`.
  This is not tested. It is the largest risk of the milestone.
- A drag needs the serial of a button press on the surface. winit does
  not give it. tuifile must get it from its own `wl_pointer`.

## Next step

Milestone 13, step 13.1: the spike. Make a small test in
`crates/tuifile/src/window/` that binds `wl_data_device` on the
connection of winit in Sway. Log enter, motion, drop and the
`text/uri-list` data. Start one drag of one fixed file to a different
program. Record the result in a handoff. When the method does not
work, write the problem and two alternatives. Do not write the full
feature in this step.

## Files to read

- `docs/STATUS.md`: the steps and the rules of milestone 13.
- `crates/tuifile/src/window/mod.rs`: the eframe window of tuifile.
- `crates/tuifile/src/mouse.rs`: the mouse events and the actions.
