# Status

| Subject | Value |
|---|---|
| Current milestone | 2: marks and file operations |
| Latest handoff | `docs/handoff/0004-uat-01-fixes.md` |

## Milestones

| No. | State |
|---|---|
| 0 | Complete |
| 1 | Complete |
| 2 | Next |
| 3 to 10 | Not started |

## Steps of milestone 2

The steps are not planned. The first session of milestone 2 writes
the steps in this table. Read `docs/PLAN.md`, the section "Integrity of
files".

## Steps of milestone 1

| Step | Content | State |
|---|---|---|
| 1.1 | `tuifile-core`: location, VFS trait, local VFS, entry model, sort orders. Tests and benchmarks. | Complete |
| 1.2 | `tuifile`: terminal start and stop, panic hook, `tracing` to a file, event loop, the `Action` enum, the Double Commander keymap for navigation. | Complete |
| 1.3 | `tuifile`: two panels, the cursor, Tab, Enter, Backspace, hidden files (Ctrl+H), the phosphor theme. | Complete |
| 1.4 | `tuifile`: the status bar, the function key bar, the asynchronous read of directories in batches, the speed targets. | Complete |
| 1.5 | `xtask`: the command `demo-dir`. It makes test data: many file types, hidden files, symbolic links, long names, Unicode names and a directory with 100,000 entries. | Complete |
| UAT 01 | The user tests the look and feel of milestone 1. | Approved |

## UATs

| No. | Milestone | Result |
|---|---|---|
| 01 | 1 | Approved |
