# Handoff 0057: spike of drag and drop on Wayland

## Goal

Milestone 13, step 13.1. Find if tuifile can bind `wl_data_device` on
the Wayland connection of winit in Sway.

## Commits

- `ad48eb5` window: Add a Wayland data device for drag and drop
- `6972146` clipfiles: Read the paths of a drop on a terminal
- The commit of this handoff: docs: Write handoff 0057

## State

- The method works. `crates/tuifile/src/window/dnd.rs` makes a second
  event queue on the connection of winit. A thread reads it.
- The test used a headless Sway, a GTK 3 window and a virtual pointer
  (`zwlr_virtual_pointer_v1`). A drag of two files from GTK to tuifile
  gave `DndEvent::Drop` with the two paths and the correct position.
- The window only writes the drop events to the log.
- A drag from tuifile is in the code, but it has no test yet. The
  application does not start it yet.
- `tuifile-core::clipfiles::parse_dropped_text` reads a terminal paste
  of dropped files. Step 13.6 uses it.

## Open problems

- The module uses `unsafe` for the raw display and surface. The
  workspace denies `unsafe_code`. The module has a local `allow`.
- A drop accepts only the action copy. A move lets the source delete
  its files before the copy job is complete.

## Next step

Milestone 13, step 13.2. Write the section "Drag and drop" in
`docs/PLAN.md`. Add the terms to `docs/glossary.md`.

## Files to read

- `docs/STATUS.md`: the steps and the rules of milestone 13.
- `crates/tuifile/src/window/dnd.rs`: the Wayland code.
