# Handoff 0070: The size base

## Goal

Step 15.1: add the config key `size_base` (1000 or 1024). Use one size
format in both programs.

## Commits

- `68785bc` core: Add the config key size_base for size units

## State

The module `tuifile_core::size` has `human_size` (four characters,
units K, M and G) and `format_size` (long names). The base is a global
value that `size::set_base` sets. `tuifile` sets it at the start and at
each reload of the config. `tuifile-view` sets it when it starts and for
each file load. A value other than 1000 or 1024 is a config error. The
default is 1024. `docs/PLAN.md` and the glossary tell about the key.
The panels, the status bar, the dialogs and the job progress use
`human_size`. The viewer uses `format_size`. The viewer shows `KiB`
for 1024 and `KB` for 1000.

## Open problems

- The viewer does not use the letters K, M and G in its long format.
  Change it if the user wants this.
- The multi-rename counter fields do not get a cursor on a click.
- In terminal mode without Wayland, a copy to the clipboard shows an
  error.

## Next step

Step 15.2: the copy options in the dialogs of F5 and F6. Rename with a
pattern, keep the owner, the permissions and the times, links. Add
integrity tests. Ask the Opus model to review the change.

## Files to read

- `docs/BACKLOG.md`: the content of milestone 15.
- `docs/PLAN.md`: the section "Integrity of files".
- `docs/STATUS.md`: the steps of milestone 15.
