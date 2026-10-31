# Handoff 0050: step 11.1, the audit list

## Goal

Find the known critical bugs and CVEs of Midnight Commander and Double
Commander. Write the steps of milestone 11.

## Commits

- The commit of this handoff: docs: Add the audit list and the steps of
  milestone 11

## State

- `docs/audit.md` has 23 rows, A1 to A23. Each row gives a class of
  problem, the area of tuifile, the check and the step. Rows A21 to A23
  come from the CVE list of the user from cvedetails.com.
- `docs/STATUS.md` has the steps 11.1 to 11.6 and UAT 11.
- The code did not change.
- A first search of the code found these data:
  - The panels do not replace control characters in names. Only the
    terminal viewer (`tuifile/src/viewer.rs`) does this.
  - `tuifile/src/external.rs` uses `sh -c` for the command line only.
    Other commands use a list of arguments.
  - The IPC socket uses the default umask. When `XDG_RUNTIME_DIR` is not
    set, the socket is in the system temporary directory.
  - `archive/index.rs` (`normalize`) refuses names with `..`.

## Open problems

- The research did not find a CVE for Double Commander. The DC rows come
  from its issue trackers.
- Some MC rows come from general knowledge, not from a CVE.
- The open problems of handoff 0049 are in rows A17 and A18.

## Next step

Do step 11.2 of milestone 11. Replace each control character in a name
before the program draws it. Do this in the panels, the status bar, the
dialogs, the find results, the tab bar and the list of the viewer. Use
one shared function. Add tests for the function. Set row A1 in
`docs/audit.md` to "Fixed". The step is complete when all checks pass.
Step 11.2 changes the look of names, but a UAT is necessary only at the
end of the milestone.

## Files to read

- `docs/audit.md`: the rows and the states.
- `docs/STATUS.md`: the steps of milestone 11.
- `crates/tuifile/src/viewer.rs`: the current filter of control
  characters.
