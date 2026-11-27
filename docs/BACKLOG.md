# Backlog

This document lists the features for future milestones. The list comes
from a comparison with Double Commander 1.2.11 and its `master` branch
(November 2026). A feature in this list is not yet in `docs/PLAN.md`.

## Approved features

The user approved these features. Put each feature in a milestone.

### Stash

A stash is a virtual list of entries. The entries can come from different
directories and from different VFS types. Double Commander adds the stash
on its `master` branch.

- The user adds the cursor entry or the marked entries to the stash.
- The user adds entries from the search results tab.
- The stash shows in a tab, as the search results tab does.
- The user can copy, move, delete or pack the entries in the stash.
- An action removes entries from the stash. This action does not delete
  the files.

Look at `SearchVfs` before you design the stash. The two VFS types have
the same function.

### Size units of 1000 or 1024

The user selects the base of the size units in the configuration file.

- `1024`: 1 KiB is 1024 bytes. This is the default.
- `1000`: 1 kB is 1000 bytes.

The setting applies to the panels, the status bar, the dialogs and the
job progress.

## Rejected features

Do not add these features.

| Feature | Reason |
|---|---|
| Built-in terminal | tuifile runs in a terminal. In window mode, tuifile starts the terminal of the user. |
| Copy of attributes from a different file | The user does not need it. |

## Features to decide

These features are in Double Commander but not in tuifile. The user did
not decide about them yet.

- Panel views: brief view, thumbnail view, column sets, branch view,
  tree panel.
- Tabs: locked tabs, tab names, saved tab sets.
- Quick search by typing, without a filter.
- File operations: properties dialog, symbolic links and hard links,
  checksum files, split and combine, wipe.
- Marks: save and restore marks, mark by extension.
- Synchronization of directories, with a preview before the job starts.
  Double Commander did much work on this feature in 2026.
- Comparison of the contents of two files.
- Search: filters for date, size and permissions, search in archives and
  in remote VFS types, saved search templates.
- VFS types: SMB, MTP, WebDAV.
- Archives: encryption, archives in parts, archive test.
- A user menu with external commands.
- File colors by pattern.
- Viewer: text encoding, line numbers, next and previous file.
- Command line options for the start paths. Single-instance mode.
