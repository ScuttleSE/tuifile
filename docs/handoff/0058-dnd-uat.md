# Handoff 0058: drag and drop is complete, UAT 13 is ready

## Goal

Milestone 13, steps 13.2 to 13.6. Write the plan for drag and drop.
Make the drop, the drag to other programs, the drag between the panels
and the paste in terminal mode. Prepare UAT 13.

## Commits

- `d6d4f93` docs: Add the plan for drag and drop
- `f4d2a24` app: Open the copy dialog for a drop of files
- `7094079` app: Drag entries to other programs and between panels
- `20b90b6` docs: Tell when Shift selects a move for a drop
- `26aacce` app: Read a paste of paths in terminal mode as a drop
- The commit of this handoff: docs: Prepare UAT 13 drag and drop

## State

- `docs/PLAN.md`, section "Drag and drop", tells the behavior.
- `crates/tuifile/src/app/dnd.rs` has the drop logic and the state of
  a drag with the left button. `Input::Drop` carries a drop.
- `crates/tuifile/src/window/dnd.rs` has the Wayland code. The window
  gives `App::drag_out` to the application.
- `crates/tuifile/src/window/keys.rs` and `crates/tuifile/src/mouse.rs`
  have the new inputs `LeftDrag` and `LeftUp`.
- The Opus model reviewed the code. The commit `7094079` has the fixes.
- The agent tested the drop, the drag to GTK and the drag between the
  panels in a headless Sway. A virtual pointer did the drags.

## Open problems

- The drop on a terminal has no test with a real terminal. In the
  headless Sway, kitty did not paste the paths. Test 14 of the UAT
  checks it.
- During a drop from a different program, the window does not have
  the keyboard focus. Then Shift has no effect.
- tuifile uses `unsafe` code in `window/dnd.rs`.

## Next step

UAT 13. The user does the tests in `docs/uat/13-drag-and-drop.md`.
Then write each problem as a task in the section "Changes from this
UAT". Fix each problem in its own commit.

## Files to read

- `docs/uat/13-drag-and-drop.md`: the tests.
- `docs/PLAN.md`, section "Drag and drop": the behavior.
- `crates/tuifile/src/app/dnd.rs` and `crates/tuifile/src/window/dnd.rs`.
