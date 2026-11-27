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

### Split and combine files

- Split a file into parts of a size that the user selects.
- Write a checksum file with the parts.
- Combine the parts into one file. Verify the checksum after the job.
- Obey the integrity rules in `docs/PLAN.md`.

### Secure delete

- Write data on the contents of a file before the job removes the file.
- The user selects the number of passes.
- Show a warning: secure delete is not reliable on SSDs and on file
  systems that use copy-on-write.

### Copy options

- Rename the targets with a pattern, for example `*.bak`.
- Keep or ignore the owner, the permissions and the times.
- Copy a link as a link, or copy the file that the link points to.

### Synchronization of directories

- Compare two directory trees by name, size, time or contents.
- Show a preview with an action for each entry. The user can change
  each action.
- Copy to the left, copy to the right, or copy in the two directions.
- Delete entries and empty directories, if the user selects this.
- Use filters with patterns.
- Work with all VFS types: local, archives, SFTP and FTP.
- Verify the copies, if the user selects this.
- Run the synchronization as jobs in the job queue.

Start from the directory compare of milestone 9. Ask the Opus model to
review the design, because the feature copies and deletes files.

### Search, part 2

- Filters for the date, the size and the permissions.
- Find files that do not contain a text.
- A limit for the depth of the search.
- Search for hexadecimal bytes.
- Search in archives and in remote VFS types.
- Save and load search templates.

### Research: MTP

Find a method to access phones and cameras with MTP. Do not write code
before the user approves the result.

- Find Rust crates for MTP. Check their licenses.
- Compare these crates with `gvfs` and with `libmtp`.
- Write the result in a handoff.

### File colors by pattern

- The theme gives a color for each group of files, for example
  archives, images and executable files.
- The user adds groups with patterns in the configuration file.

### Viewer, part 3

- Select the text encoding. Detect the encoding automatically.
- Show line numbers.
- Rotate images.
- Show the next file or the previous file in the directory.

### Single-instance mode and command line options

- Single-instance mode: a second start of tuifile sends its paths to the
  tuifile that runs. Use the IPC of `tuifile-core`.
- Command line options for the start path of the left panel, the right
  panel and the active panel.
- A command line option to open the paths in new tabs.

## Rejected features

Do not add these features.

| Feature | Reason |
|---|---|
| Built-in terminal | tuifile runs in a terminal. In window mode, tuifile starts the terminal of the user. |
| Copy of attributes from a different file | The user does not need it. |

## Features for later

These features are in Double Commander but not in tuifile. They are not
approved for work now.

- Panel views: brief view, thumbnail view, column sets, branch view,
  tree panel.
- Tabs: locked tabs, tab names, saved tab sets.
- Quick search by typing, without a filter.
- A drive bar with mount and unmount.
- Properties dialog: permissions, owner and times.
- Make symbolic links and hard links.
- Make and verify checksum files.
- Marks: save and restore marks, mark by extension, mark the same or
  the different entries as in the other panel.
- Comparison of the contents of two files.
- VFS types: SMB, WebDAV, cloud storage.
- Archives: encryption, archives in parts, archive test, one archive for
  each entry.
- Built-in editor.
- A user menu with external commands. Lua scripts.
- Translations.
