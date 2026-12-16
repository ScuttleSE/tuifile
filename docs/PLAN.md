# Plan

This document gives the architecture and the milestones of tuifile.
`docs/STATUS.md` tells which milestone is the current milestone.

## Goal

tuifile is a file manager for Linux. It has two panels, like
Midnight Commander and Double Commander. The default keymap is the keymap
of Double Commander. tuifile shows its panels in a Wayland window. The
option `--terminal` shows them in a terminal. A second program,
`tuifile-view`, shows files in a Wayland window.

## Decisions

| Subject | Decision |
|---|---|
| Language | Rust, stable toolchain, edition 2024. |
| Platform | Linux only. Wayland first. |
| TUI | `ratatui`. The default is window mode: an `eframe` window with the app_id `tuifile` shows the cell grid. The option `--terminal` selects terminal mode with `crossterm`. |
| Async code | `tokio`. Jobs and directory reads send results to the TUI through channels. |
| Viewer | `eframe` and `egui`, with only the Wayland backend of `winit`. The app_id is `tuifile-view`. |
| Archives | Use pure Rust crates for zip, tar, 7z, gz, bz2 and xz. Use external tools for other formats. |
| Licenses | Do not use crates with an AGPL or GPL license. For example, do not use `mupdf`. |
| Logs | `tracing`, to a file in `$XDG_STATE_HOME/tuifile/`. |

## Workspace

| Path | Function |
|---|---|
| `crates/tuifile-core` | Shared code: VFS, file type detection, syntax highlight, themes, IPC protocol, config types. |
| `crates/tuifile` | The TUI file manager. |
| `crates/tuifile-view` | The viewer. |
| `xtask` | Tools for development, for example `cargo xtask doclint`. |

### Modules of `tuifile`

| Module | Function |
|---|---|
| `app` | The state of the program and the event loop. The loop gets keys, timer events and job events. |
| `action` | The `Action` enum. Each key, menu entry and palette entry gives an action. |
| `keymap` | The Double Commander keymap and the changes from the config. |
| `panel` | Panels, tabs, entries, the cursor, marks and sort orders. |
| `ops` | The job queue. Copy, move, delete, extract and pack. |
| `dialog` | The dialogs: confirm, input, conflict, progress and multi-rename. |
| `lsd` | The layout of the columns of the lsd style and the sort key of a header click. |
| `ui` | The drawing code. It reads the state. It does not change the state. |
| `window` | Window mode: the Wayland window, the grid backend and the conversion of keys. |
| `viewer` | The terminal viewer (F3). |

## Rules of the design

1. Each path is a location: a VFS and a path. Thus a copy from an archive
   to a local directory uses the same code as a local copy.
2. Do not do file system operations in the UI thread. Jobs and directory
   reads run in tokio tasks. They send messages to the event loop.
3. Each key goes through the keymap and gives an action. Widgets do not
   read keys directly.
4. The drawing code does not change the state.
5. A `notify` watcher reads a directory again when its content changes.
   A second watcher reads the config file again when it changes.

## Speed and response

The program must be fast and must respond immediately. Use these
targets:

| Subject | Target |
|---|---|
| Start to first frame | Less than 50 ms on a local directory. |
| Key to frame | Less than 16 ms. |
| Directory with 100,000 entries | The first entries show in less than 100 ms. Scroll and sort do not stop the TUI. |
| Memory for each entry | Less than 200 bytes, without the name. |

Rules:

1. Draw a frame only when the state changes. Do not draw on a fixed
   timer when no change occurs.
2. Read directories in a background task. Send the entries in batches.
   Show the first batch immediately.
3. Sort and filter with a cache of keys. Do not sort the full list
   again for each change of the cursor.
4. Draw only the visible lines of a list.
5. Keep the entries compact. Do not keep a copy of a full path in each
   entry.
6. Show a progress indicator when an operation takes more than 200 ms.
7. Use `criterion` benchmarks for the directory read, the sort and the
   frame draw. A change must not make a benchmark slower by more than
   10 percent.

The TUI must look smooth: no flicker, no jumps of the cursor, no
partial frames. The dialogs have the same layout and the same keys.

## Integrity of files

A copy or a move must never cause a loss of data. This rule is more
important than speed.

1. Write each target file to a temporary file in the target directory.
   Use the name `.tuifile-<random>.part`.
2. When the write is complete, call `fsync` on the file. Then rename the
   file to its final name. Then call `fsync` on the directory. A job
   calls `fsync` on a directory one time, after the last file in it.
   It calls `fsync` on each new directory up to the target directory
   before it removes a source.
3. Do not remove or overwrite an existing file before the new file is
   complete. An overwrite after a conflict also uses rule 1 and rule 2.
4. A move in one file system uses `rename`. A move to a different file
   system is a copy, then a check, then the removal of the source. Remove
   the source only after the copy of all of its content is complete.
5. Use the fast kernel functions when they are available: `FICLONE`
   (reflink), then `copy_file_range`. If they fail, use a normal copy
   with a large buffer.
6. Keep the metadata: permissions, owner when possible, modification
   time, extended attributes and ACLs. Copy a symbolic link as a link.
   Do not follow it.
7. Never follow a symbolic link when you delete a directory tree.
8. Do not copy or move a directory into itself.
9. When a job fails or the user stops it, remove the temporary files.
   The source must not change.
10. Check the free space before a large copy. Show an error if the
    space is not sufficient.
11. The user can enable a check of the content after the copy. The check
    compares a BLAKE3 hash of the source and of the target.
12. Show each error to the user. Do not ignore an error. The user can
    select retry, skip, skip all or stop.
13. The move to the trash uses only `rename`. When the trash is on a
    different file system, show an error. Do not copy to the trash.
14. Never write to a link that another user can prepare. Before a
    move to the trash, check that each trash directory belongs to the
    user and is not a link.

Test these rules. Use tests that cause errors, for example a full disk,
a file without read permission and a stop in the middle of a copy.

### Job queue

The job queue runs each job in a blocking task. Each job has a
placement:

- "now": the job starts immediately. It runs together with the other
  jobs.
- "queue 1" to "queue 9": the job waits in the queue. A queue runs one
  job at a time, in the order of the list. Different queues run at the
  same time.

Each new job goes to the end of queue 1. Thus the jobs run one after
the other. The button "Start now" in the dialogs of copy, move, delete
and trash gives the placement "now". The job list can move a job that
waits to a different queue.

Each job takes a place on its device before its work starts. The device
is the disk of the target, or the server of a remote location. The
config key `jobs_per_device` gives the number of places for each
device. The default is 2. The range is 1 to 16. A job without a place
has the state "waits for device".

A pause applies at the next check of the stop signal. Thus a paused job
keeps its files in a correct state. A stop ends a pause. A paused job
keeps its place on the device. A paused job on a server can get a
timeout. Then the job shows an error with retry.

These limits apply:

- The job queue does not lock files. Do not start two jobs on the same
  files. An overwrite after a conflict can replace a file that a
  different job wrote after the check.
- The device is only the disk of the target. The disk of the source has
  no limit.
- Paused jobs can use all places of a device. Then the other jobs on
  this device wait.
- A paused job keeps its temporary file. When the program is killed
  during a pause, the temporary file stays.

More than one job can ask a question. One question shows at a time.
The next question shows after the answer.

The progress dialog shows the first job that started. Its button "Stop"
stops this job only.

### Job list

F12 opens the job list. Each row shows the number, the placement, the
state, the name, the progress and the current file of a job. These keys
apply:

| Key | Function |
|---|---|
| Up, Down, Home, End | Select a job. |
| Space, P | Pause the selected job, or continue it. |
| Delete, S | Stop the selected job. A job that waits leaves the list. |
| Ctrl+Up, `-` | Move the selected job that waits one place up. |
| Ctrl+Down, `+` | Move the selected job that waits one place down. |
| Q | Move the selected job that waits to the next placement. |
| Esc, Enter, F10, F12 | Close the job list. |

Only a job that waits can move. The order of the placements is "now",
queue 1 to queue 9, then "now" again. A wheel scrolls the selection. A
click selects a job.

### Copy options

The dialogs of F5 and F6 for local directories have these fields. Tab
and Shift+Tab move the focus through the fields and the buttons. Enter
in a field pushes "OK".

| Field | Default | Function |
|---|---|---|
| Target directory | The directory of the inactive panel | The directory that gets the entries. |
| Target pattern | `*.*` | The pattern for the names of the targets. |
| Keep the owner | On | Keep the owner and the group, when the user has the permission. |
| Keep the permissions | On | Keep the permissions and the ACLs. When off, a new file gets the mode `0666` without the bits of the umask. A new directory keeps the mode that it got from the umask. |
| Keep the times | On | Keep the access time and the modification time. When off, the targets get the current time. |
| Copy the files that links point to | Off | Only in the copy dialog. Copy the entry that a link points to, not the link. A link that points to no entry stays a link. |

A checkbox uses one row. Space or a click changes it. A letter key in
a checkbox pushes the button with this hotkey.

The target pattern has the syntax of Double Commander. The last `.` divides
the pattern into a name part and an extension part. `*` is the full
original part. `?` is the character of the original part at the same
position. Other characters stay. A `.` at the start of a name is a
part of the base name. When the extension part of the result is empty,
the name has no `.` at the end.

| Pattern | Name | Result |
|---|---|---|
| `*.*` | `file.txt` | `file.txt` |
| `*.bak` | `file.txt` | `file.bak` |
| `*.bak` | `Makefile` | `Makefile.bak` |
| `new_*.*` | `file.txt` | `new_file.txt` |
| `???.*` | `abcdef.txt` | `abc.txt` |
| `*` | `file.txt` | `file` |
| `*.bak` | `.bashrc` | `.bashrc.bak` |

The target pattern changes only the names of the entries that the user selected.
The entries in a selected directory keep their names. With a target pattern,
a copy into the same directory is possible.

These rules keep the data safe:

1. An empty target pattern or a target pattern with `/` shows an error. The job does not
   start.
2. A target pattern that makes an empty name, `.` or `..` stops the job before
   the first write.
3. When a target is a different source, the job stops before the first
   write. Such a target can replace a source before its copy.
4. When two sources of a move have the same target, the job stops
   before the first write. In a copy, the second target gives a
   conflict.
5. A target with a new name obeys all rules in "Integrity of files".
   An existing target gives a conflict.
6. A move never follows links. A move in one file system uses `rename`.
   Thus it keeps all metadata.
7. A copy that follows links shows an error for a link to a directory
   that contains the link. The user can skip it.

The dialogs for archives and remote VFS types do not have the options.

### Split and combine

The menu "File" has the choices "Split file" and "Combine files". They
have no keys. They work only in local directories.

"Split file" splits the file at the cursor into parts. The dialog has
two fields:

| Field | Default | Function |
|---|---|---|
| Target directory | The directory of the inactive panel, when it is local. Else the active directory. | The directory that gets the parts. |
| Part size | `100M` | The size of each part. The last part can be smaller. |

The part size is a number with an optional unit K, M, G or T, for
example `700M` or `1.5G`. The size base gives the value of the units.
The text can end with `B` or `iB`. A number without a unit is a number
of bytes. A split makes a maximum of 9999 parts.

The parts have the names of Double Commander: `name.001`, `name.002`
and so on. A part number with more than three digits has more digits.
The split also writes the checksum file `name.blake3`. Each line of the
checksum file has a BLAKE3 hash in hexadecimal, two spaces and a file
name. The first line is the full file. The other lines are the parts in
their sequence. This is the format of `b3sum`. Thus the command
`b3sum --check name.blake3` checks the parts.

"Combine files" needs the cursor on a part or on the checksum file. The
dialog has the field "Target directory". The job reads the checksum
file. The parts must be in the directory of the checksum file. The new
file gets the name in the first line.

These rules keep the data safe:

1. The jobs run in the job queue. The progress dialog shows them. The
   user can stop them.
2. The jobs do not write to the source file, the parts or the checksum
   file of a combine.
3. A split writes all parts and the checksum file to temporary files
   first. Then it renames the parts. The checksum file is the last
   rename. A stop or an error before the renames removes all temporary
   files. Thus no part stays.
4. A combine writes the new file to a temporary file. It compares the
   hash of each part and of the full file before the rename. A bad hash,
   a missing part, a stop or an error removes the temporary file. Thus
   no new file stays.
5. A target that exists gives a conflict. "Skip" ends the job and
   changes nothing. An overwrite also uses a temporary file.
6. A name in the checksum file must be a name in the directory. A name
   with `/` gives an error. The new file of a combine must not be a part
   or the checksum file.
7. When the source file changes during a split, the job stops with an
   error.

A failure during the renames of a split can keep some parts without a
checksum file. A combine then shows an error. When the split replaces
an old checksum file, the combine finds the bad parts by their hashes.

### Secure delete

The menu "File" has the choice "Wipe (secure delete)". It has no key. It
works only in local directories. Another VFS shows an error.

The secure delete uses the marked entries or the cursor entry. The
dialog has the field "Number of passes". The default is 3. The maximum
is 35. The dialog shows a warning: a secure delete is not reliable on
SSDs and on flash memory. It also does not work on a copy-on-write file
system. The focus starts in the field. Enter pushes "Cancel". The user
must select the button "Delete".

The job does these steps for each regular file:

1. It writes over all the contents of the file one time for each pass.
   The last pass writes zeros. The other passes write random data. Thus
   a file that a secure delete stopped is easy to identify.
2. It calls `fsync` on the file after each pass.
3. It removes the file. It calls `fsync` on each directory of the
   entries at the end.

The job enters directories and removes them when they are empty. These
rules keep the data safe:

1. The job never follows a symbolic link. It opens each file with
   `O_NOFOLLOW` and compares the device and the inode with the entry. It
   removes a link, but it does not write to the target of the link.
2. The job does not write to a device, a pipe or a socket. It only
   removes the entry.
3. A file with more than one hard link gives an error. A write would
   change the data of the other names.
4. A file on a copy-on-write file system gives an error. The job finds
   btrfs, zfs, bcachefs, f2fs and nilfs2 with `statfs`. The user can
   skip the file or stop the job. Then the user can use "Delete".
5. Errors use the error dialog: retry, skip, skip all or stop.
6. A stop keeps the current file. Its contents can be changed.

The job opens each file for write. Thus a file without write
permission gives an error, also when the directory has write
permission. The job cannot detect an SSD. The dialog always shows the
warning.

## Keymap

The default keymap is the keymap of Double Commander.

| Key | Action |
|---|---|
| Tab | Make the other panel the active panel. |
| Enter | Open the cursor entry. |
| Backspace | Open the parent directory. |
| Insert | Set or remove the mark of the cursor entry. Move the cursor down. |
| Space | Set or remove the mark. Move the cursor down. When the mark goes on a local directory, a background task calculates its size. The size column shows the size in place of `<DIR>`. Only Space calculates the size. |
| `+` / `-` / `*` | Mark with a pattern. Unmark with a pattern. Invert the marks. |
| Ctrl+A | Mark all entries. |
| F3 | Open the terminal viewer. An image opens in the viewer window when Wayland is available. |
| Shift+F3 | Open the file in the viewer in focused mode. |
| F4 | Edit the file with `$EDITOR`. |
| F5 / F6 | Copy or move to the inactive panel. |
| Shift+F6 / F2 | Rename the cursor entry in the panel (inline rename). |
| F7 | Make a directory. |
| F8 / Shift+F8 | Move to the trash. Delete permanently. |
| Delete / Shift+Delete | Move to the trash. Delete permanently. |
| F9 | Start or stop follow mode of the viewer. |
| F10 / Ctrl+Q | Quit. |
| F12 | Show the job list. |
| Alt+F5 | Pack the marked entries into an archive. |
| Ctrl+C / Ctrl+X | Put the marked entries in the clipboard. A paste copies them or moves them. |
| Ctrl+V | Copy or move the files of the clipboard to the active panel. |
| Alt+C | Put the full paths of the marked entries in the clipboard as text. |
| Alt+F7 | Find files. The results show in a result tab of the inactive panel. |
| Esc | Stop the search of the active result tab. |
| Ctrl+M | Open the multi-rename dialog. |
| Ctrl+S | Open the quick filter of the active panel. |
| Shift+F2 | Compare the directories of the two panels. |
| Ctrl+F2 | Synchronize the directories of the two panels. |
| Alt+Q | Show or hide the preview panel. |
| Alt+A | Add the selected entries to the stash. |
| Alt+S | Show the stash. |
| Alt+Delete | Remove the selected entries from the stash. |
| Ctrl+T / Ctrl+W | Open a tab. Close the tab. |
| Ctrl+Tab / Ctrl+Shift+Tab | Go to the next tab. Go to the previous tab. |
| Ctrl+Page Down / Ctrl+Page Up | Go to the next tab. Go to the previous tab. Many terminals do not send Ctrl+Tab. |
| Ctrl+D | Open the hotlist. |
| Alt+Left / Alt+Right | Go back or forward in the history of the tab. |
| Alt+Down | Open the history menu of the tab. |
| Ctrl+U | Swap the panels. The active side does not change. |
| Ctrl+Left / Ctrl+Right | Open the cursor directory in the other panel. On a file or on `..`, open the directory of the active panel. |
| Alt+F1 / Alt+F2 | Open the mount menu for the left or the right panel. |
| Alt+O | Open the menu "Open with" for the cursor file. |
| Alt+T | Open the theme menu. |
| F1 | Open the help screen. |
| Ctrl+F | Open the connection menu. |
| Ctrl+Shift+F | Close the remote VFS of the active panel. |
| Other text keys | Write in the command line. |

### Keymap changes

The section `[keys]` of the config changes the main keymap. Each line
gives a key name and an action name. The action `none` removes the
binding of the key. A text key without a binding writes in the command
line.

A key name has zero or more modifiers and one key, with `+` between
them. The modifiers are `ctrl`, `alt` and `shift`. The case is not
important. The config can use these keys and each single character:

```text
f1 to f24 up down left right pageup pagedown home end enter esc
tab backspace insert delete space
```

The config can use these action names:

```text
quit cursor_up cursor_down page_up page_down cursor_home
cursor_end open parent switch_panel toggle_hidden sort_by_name
sort_by_extension sort_by_size sort_by_time refresh toggle_mark
toggle_mark_size
invert_marks mark_all mark_pattern unmark_pattern copy move
rename make_dir trash delete show_jobs edit view theme_menu
new_tab close_tab next_tab prev_tab swap_panels open_in_other
back forward history hotlist pack follow view_focused clip_copy
clip_cut clip_paste copy_paths open_with find multi_rename
quick_filter compare preview_panel stop_search connect disconnect
edit_config menu_bar about
```

The action `edit_config` opens the config file in the editor. When the
file does not exist, the program makes it with examples in comments.
The action has no default key. The menu Configuration shows it.

Example:

    [keys]
    "ctrl+h" = "none"
    "alt+h" = "toggle_hidden"
    "f2" = "view"

The changes apply only to the main keymap. The keymaps of the dialogs,
the terminal viewer and the command line do not change. The labels of
the function key bar do not change.

### Tabs

Each panel has one or more tabs. A new tab shows the directory of the
active tab. When a panel has more than one tab, the bottom border of
the panel shows the tab bar. Each label has the number of the tab and
the name of the directory. The label of the active tab has reverse
colors.

The program reads the directory of a tab again when the tab becomes
the active tab. The state file keeps the tabs of each panel.

The state file keeps each path exactly. A UTF-8 path is a TOML string.
A path that is not UTF-8 is a table with the bytes of the path, for
example `{ bytes = [47, 255] }`.

### History and hotlist

Each tab keeps a history of a maximum of 100 directories. Alt+Left and
Alt+Right move in the history. A new directory removes the directories
after the current position. The history menu shows the newest
directory first.

The hotlist is a list of directories that the user saved. Ctrl+D opens
the hotlist menu. The state file keeps the hotlist.

| Key in the menu | Action |
|---|---|
| Up / Down / Home / End | Select a directory. |
| Enter | Go to the selected directory in the active panel. |
| Insert / `a` | Add the directory of the active panel. Only the hotlist. |
| Delete / `d` | Remove the selected directory. Only the hotlist. |
| Esc / F10 | Close the menu. |

### Keys of the terminal viewer

| Key | Action |
|---|---|
| Esc / F3 / F10 / `q` | Close the terminal viewer. |
| Up / Down / Page Up / Page Down / Space | Scroll. |
| Home / End | Go to the start or the end of the file. |
| Left / Right | Scroll the text horizontally when the wrap is off. |
| F2 / `w` | Start or stop the wrap of long lines. |
| F4 / `h` | Change between text and hex. |
| F7 / `/` | Search. Lower-case text ignores the case. |
| `n` / Shift+F7 / `p` | Find the next match. Find the previous match. |

The terminal viewer reads a maximum of 16 MiB of a file.

### Command line

Text keys write in the command line. When the command line is empty,
Space, `+`, `-` and `*` keep their actions. When it has text, Enter
runs the command, Esc clears the line, and Left, Right, Backspace and
Delete edit the text.

The command runs with `sh -c` in the directory of the active panel.
The command `cd` changes the directory of the active panel. In
terminal mode, the command gets the terminal. In window mode, the
output opens in the terminal viewer after the command stops.

## Menu bar

The menu bar is the first line of the screen. It is always visible
in the panel screen, in the terminal mode and in the window mode. The
panels, the status bar, the command line and the function key bar use
the other lines. The viewer screen has no menu bar.

The bar shows six menus from left to right: File, Mark, Commands,
Show, Configuration and Help. The first letter of each title has the
accent color. The open menu has the color of the cursor line.

Each menu choice has a label and an action. A menu is a drop-down list
under its title. Each choice shows the key of its action at the right
side. The text comes from the keymap. When the user binds a different
key in the section `[keys]`, the menu shows the new key. A missing key
gives an empty text.

| Input | Result |
|---|---|
| Esc in the panels | Open the menu File. When a search runs in the active tab, stop the search instead. |
| Click on a title | Open the menu. |
| Left, Right | Open the previous or the next menu. The first and the last menu are neighbors. |
| Up, Down, Home, End | Select a choice. The selection stops at the first and the last choice. |
| Enter, click on a choice | Close the menu bar. Start the action of the choice. |
| A letter | Start the first choice with a label that begins with the letter. The case is not important. |
| Esc, F10, click outside | Close the menu bar. |

F10 quits the program only when the menu bar is closed. A dialog has
priority over the menu bar. The menu bar has priority over the keys of
the panels. The action `menu_bar` is the default action of Esc.
The action `stop_search` stays available for a key in the config.

The menus have these choices:

| Menu | Choices |
|---|---|
| File | View, Edit, Open with, Copy, Move, Rename, New directory, Move to trash, Delete, Pack, Split file, Combine files, Multi-rename, Quit |
| Mark | Mark/unmark, Mark all, Invert marks, Mark by pattern, Unmark by pattern, Copy paths |
| Commands | Find, Compare directories, Synchronize directories, Quick filter, Hotlist, History, Connect, Disconnect, Jobs |
| Show | Hidden files, Sort by name, Sort by extension, Sort by size, Sort by time, Preview panel, Refresh, Swap panels, New tab, Close tab |
| Configuration | Edit config file, Theme |
| Help | Keys, About tuifile |

The choice "About tuifile" shows the version and the path of the config
file. The menu Configuration has no choice for the file associations,
because they have no action. The user opens them from the menu "Open
with".

### Help screen

The action `show_help` opens the help screen. F1 and the choice "Keys"
in the menu Help start it. The help screen lists the keys of all
keymaps. It builds the list from the keymaps that the program uses.
Thus a change in the section `[keys]` shows in the list.

The list has the groups Panels, Viewer, Command line, Dialogs, Menus,
Multi-rename, Quick filter and Help screen. A row shows all keys of one
action in one group and the description of the action. Each action has
a short description in the code.

| Input | Result |
|---|---|
| Up, Down, Page Up, Page Down, Home, End | Scroll the list. The list stops at the first and the last row. |
| Mouse wheel | Scroll the list by three rows. |
| A text key | Add a character to the filter. The list shows only the rows with this text in the keys or in the description. The case is not important. |
| Backspace | Remove the last character of the filter. |
| Esc, F1, F10 | Close the help screen. |

A dialog has priority over the help screen. The help screen has
priority over the menu bar and the keys of the panels.

## Mouse

The user can operate the program with the mouse, as in Midnight
Commander and Double Commander. The terminal mode and the window mode
both support the mouse. Each mouse event goes through the keymap
code as an action, as a key does.

| Mouse event | Action |
|---|---|
| Click on an entry | Make the panel the active panel. Move the cursor to the entry. |
| Double click on an entry | Open the entry. |
| Right click on an entry | Set or remove the mark of the entry. |
| Drag with the right button | Give the new mark state of the first entry to each entry that the drag passes. |
| Wheel | Scroll the list. |
| Click on a column header | Sort by the column. A second click changes the direction. |
| Click on the function key bar | Start the action of the key. |
| Click on a title of the menu bar | Open the menu. See "Menu bar". |
| Click on a dialog button | Push the button. |
| Drag with the left button | Drag the entries. See "Drag and drop". |
| Pointer on a long name | After 0.5 seconds, the full name scrolls in its column. It moves one character each 150 ms. |

## Drag and drop

The user can drag entries to a different program, drop files from a
different program on a panel and drag entries between the panels.

### Drag from a panel

The user pushes the left button on an entry and moves the pointer to a
different cell. Then the drag starts. The drag contains the marked
entries when the entry has a mark. Otherwise it contains only the entry.
The row `..` cannot start a drag. Only a local tab can start a drag.

In window mode, the drag is a Wayland drag. It offers `text/uri-list`
and `text/plain;charset=utf-8`. It offers only the action copy. Thus a
different program cannot delete the source files.

In terminal mode, the drag stays in the program. The user releases the
button on a panel. Then the drop occurs.

### Drop on a panel

The drop target is the directory entry under the pointer. When the
pointer is not on a directory entry, the drop target is the directory
of the panel. The row `..` is not a drop target.

| Condition | Result |
|---|---|
| No modifier | The copy dialog opens. It shows the drop target. |
| Shift (window mode only) | The move dialog opens. It shows the drop target. tuifile reads Shift only when its window has the keyboard focus, for example during a drag between the panels. |
| All files are in the drop target | Nothing occurs. |
| The tab is an archive or a result tab | An error shows in the status bar. |
| The tab is on a server | The upload dialog opens. |

The panel becomes the active panel. The dialog starts a job in the job
queue, as F5 and F6 do. The integrity rules of the copy apply.

A drop from a different program accepts only the action copy. When the
user selects a move, tuifile moves the files itself. The source
program does not delete them.

### Wayland

winit 0.30 has no drag and drop on Wayland. The module
`window::dnd` makes a second event queue on the Wayland connection of
the window. A thread reads the events. The module binds
`wl_data_device` and its own `wl_pointer`. The pointer gives the
serial of the push of the button. A drag needs this serial.

The compositor does not send the release of the button to the window
after a drag. Thus the module tells the window when the drag stops.

### Terminal mode

A terminal pastes text when the user drops files on it. tuifile enables
the bracketed paste. A paste of absolute paths or `file://` URIs is
a drop on the directory of the active panel. Other pastes have no
effect.

Some terminals, for example Terminator, type the URIs of dropped files.
They do not paste them. The URIs then show in the command line. When
the user pushes Enter and the command line has only `file://` URIs,
tuifile does a drop on the directory of the active panel. It does not
run a command.

## Config

The config file is `~/.config/tuifile/config.toml`. When the variable
`XDG_CONFIG_HOME` is set, the directory is `$XDG_CONFIG_HOME/tuifile`.
Each key is optional. The program reads the file before the first
frame. A `notify` watcher reads the file again after each change.

| Key | Value | Default |
|---|---|---|
| `theme` | The name of the theme at the start. | The theme of the theme menu, then `phosphor`. |
| `editor` | The editor command line, for example `"hx"` or `"code -w"`. | `VISUAL`, then `EDITOR`, then `vi`. |
| `gui_editors` | More editors that have their own window. | The built-in list. |
| `terminals` | Terminal emulators to try before the built-in list. | The built-in list. |
| `[keys]` | Changes to the keymap. See "Keymap changes". | No changes. |
| `[open]` | File associations. See "File associations". | `xdg-open` for each file. |
| `[[preview]]` | Previewers of the viewer. See "Previewers from the config". | No previewers. |
| `icons` | `true` or `false`. Show an icon in front of each name. See "Icons". | Icons in window mode. No icons in terminal mode. |
| `[file_icons]` | More icons for extensions. See "Icons". | No changes. |
| `[panel]` | The panel style and the file colors. See "Panel style". | The classic style. |
| `[[file_group]]` | File groups with a color. See "File colors". | No groups. |
| `trash` | `true` or `false`. `false` makes the action `trash` (F8, Delete) delete the entries permanently. A confirmation dialog shows each time. | `true` |
| `size_base` | The base of the size units: `1000` or `1024`. The units are K, M and G for both bases. The panels, the status bar, the dialogs, the job progress and the viewer use it. The viewer uses the names `KiB` and `MiB` for 1024 and `KB` and `MB` for 1000. | 1024 |
| `jobs_per_device` | The limit of jobs that run at the same time on one disk or one server. The range is 1 to 16. | 2 |
| `font_size` | The size of the font in points, in window mode and in the viewer. A whole number from 4 to 100. `TUIFILE_FONT_SIZE` has priority in window mode. | 15 |

When the config has `theme`, the theme menu does not change the theme
at the next start. Remove `theme` from the config to keep the selection
of the theme menu.

When the config file or a theme file has an error, a dialog shows the
errors at the start. The program then uses the defaults for the bad
file.

### Reload of the config

The watcher watches the directory of the config file, because many
editors write a new file and rename it. When the changes stop for
300 ms, the program reads the file in a background task.

The directory of the config file can be missing at the start. Then the
watcher watches the nearest directory above it that exists. When the
directory appears, the watcher watches it. The first config file then
applies without a restart. When the watch starts and the file exists,
the program reads the file one time. Thus a file that changes before
the watch starts also applies.

- When the new file has no errors, the program uses it immediately.
  The status bar shows "Reloaded the config file".
- When the new file has an error, the program keeps the current config.
  A dialog shows the errors. The program checks the TOML syntax and
  unknown keys. It also checks `[open]`, `[keys]`, `[file_icons]`, the
  previewers, the connections and the name of the theme.
- When the file is missing, the program keeps the current config.
- When the file has no change, the program does nothing. Thus the
  writes of the association editor and of the connection menu do not
  start a reload.

The reload changes the keymap, the external programs, `[open]`, the
icons, the panel style and the file groups. It also changes the size
base, the connections and the font size of the window.
The viewer reads `font_size` again for each file. It changes the theme only when the key `theme` changes.
A change of `[open]` closes the menu "Open with" and the association
editor. A change of the connections closes the connection menu. The
viewer reads `[[preview]]` again for each file. The reload does not
read the theme files again.

Example:

    theme = "mocha"
    editor = "hx"
    gui_editors = ["lite-xl"]
    terminals = ["ghostty"]

    [[preview]]
    pattern = "*.docx"
    command = "pandoc -t plain %f"

## Themes

The default theme is `phosphor`. These themes are built in:

| Name | FG | Muted | Dim | Border | Accent | Accent2 | OK | Warn | Crit | BG |
|---|---|---|---|---|---|---|---|---|---|---|
| phosphor | #c4f5d2 | #7fb592 | #3c6a4c | #1e5a37 | #39ff88 | #00d0ff | #39ff88 | #ffb000 | #ff3860 | |
| amber | #ffd99a | #c4975a | #6b4e25 | #5a3c12 | #ffb000 | #ff5f1f | #c8e05a | #ffb000 | #ff3d3d | |
| tokyo | #c0caf5 | #8a93c2 | #454b6e | #2f3561 | #7aa2f7 | #bb9af7 | #9ece6a | #e0af68 | #f7768e | |
| matrix | #b6ffb6 | #5fbf5f | #2a5a2a | #164016 | #00ff41 | #c6ff00 | #00ff41 | #e5ff00 | #ff2a2a | |
| mocha | #cdd6f4 | #a6adc8 | #6c7086 | #45475a | #cba6f7 | #74c7ec | #a6e3a1 | #f9e2af | #f38ba8 | #1e1e2e |
| macchiato | #cad3f5 | #a5adcb | #6e738d | #494d64 | #c6a0f6 | #7dc4e4 | #a6da95 | #eed49f | #ed8796 | #24273a |
| frappe | #c6d0f5 | #a5adce | #737994 | #51576d | #ca9ee6 | #85c1dc | #a6d189 | #e5c890 | #e78284 | #303446 |
| latte | #4c4f69 | #6c6f85 | #9ca0b0 | #bcc0cc | #8839ef | #209fb5 | #40a02b | #df8e1d | #d20f39 | #eff1f5 |

When BG is empty, the program uses the background of the terminal.

A theme can also set these colors. Each color has a default.

| Color | Use | Default |
|---|---|---|
| `cursor` | The background of the cursor line. | Border |
| `marked` | Marked entries. | Warn |
| `dir` | Directories. | Accent |
| `exec` | Executable files. | OK |
| `symlink` | Symbolic links. | Accent2 |
| `panel_inactive` | The border of the inactive panel. | Dim |

The user can add themes as TOML files in `~/.config/tuifile/themes/`.
The name of the file, without `.toml`, is the name of the theme. Each
key is a color name from the two tables, in lower case, with a value
`#rrggbb`. The key `base` gives the name of a built-in theme. The base
theme gives each color that the file does not set. A file without
`base` must set the nine colors from FG to Crit. The value `""` for
`bg` uses the background of the terminal. Example:

    base = "mocha"
    accent = "#f5c2e7"
    marked = "#fab387"

A theme also gives a color to each icon group. See "Icons". The
optional table `[icon_colors]` sets these colors. Each key is the name
of an icon group. Each value is `#rrggbb`. An unknown key is an error.
Example:

    base = "mocha"
    [icon_colors]
    audio = "#f5c2e7"

A theme also gives the colors of the lsd style. The optional table
`[column_colors]` sets them. See "Column colors".
### Theme menu

Alt+T opens the theme menu. The menu shows the built-in themes, then
the user themes. Each row shows the name, a text sample in the colors
of the theme and five main colors. When the selection moves, the
program shows the selected theme immediately.

| Key or mouse event | Action |
|---|---|
| Up / Down / wheel | Select the previous or the next theme. |
| Home / End / Page Up / Page Down | Select the first or the last theme. |
| Click | Select the theme. |
| Enter / double click | Keep the theme and close the menu. |
| Esc / F10 | Use the old theme again and close the menu. |

The state file keeps the name of the theme. In window mode, the
background of the window also changes.

## Icons

The panels and the preview panel show an icon in front of each name.
An icon is a glyph of a Nerd Font. The icon and a space use two
columns. Thus the name column is two columns narrower.

The module `icon` in `tuifile-core` selects the icon in this order:

1. A broken link gets the icon of a broken link.
2. The name of a directory or a file, for example `.git` or
   `Cargo.toml`.
3. The extension of a file, for example `rs` or `png`. The section
   `[file_icons]` of the config comes first, then the built-in table.
4. The kind of the entry: directory, link, executable file, special
   file or file.

The section `[file_icons]` gives an icon to an extension. The value is
an icon kind or an extension that has a built-in icon. The icon kinds
are `audio`, `video`, `image`, `archive`, `document`, `book`, `text`,
`code`, `config`, `font`, `database`, `executable` and `file`. Example:

    [file_icons]
    "m4b" = "audio"
    "nfo" = "txt"

The comparison ignores the case of the letters.

An icon belongs to an icon group or to no group. The theme gives one
color to each icon group. Thus the icon colors always fit the theme.
An icon without a group uses the color of the name. The icon of a
`[file_icons]` entry keeps the group of the icon kind or of the
extension that the value names. The section cannot set a color. The
cursor line and the marks change only the name.

| Icon group | Use | Default color |
|---|---|---|
| `code` | Source code files. | Accent |
| `shell` | Shell scripts and `Makefile`. | OK |
| `config` | Configuration files, `Dockerfile`. | Muted |
| `doc` | Documents, books, presentations. | Accent2 |
| `web` | HTML, CSS, JSON, XML. | Mix of Accent and Crit |
| `data` | CSV and spreadsheets. | Mix of OK and Accent2 |
| `image` | Images. | Mix of Accent and Accent2 |
| `audio` | Audio files. | Mix of Accent2 and Crit |
| `video` | Video files. | Warn |
| `archive` | Archives and packages. | Mix of Warn and OK |
| `git` | Files and directories of Git. | Crit |

A mix is the mean of the two colors, for each of red, green and blue.

In window mode, the program has a built-in Nerd Font: Symbols Nerd
Font Mono. The font has the MIT license. The file is in
`crates/tuifile/fonts/`. It is a fallback font after the main font.
Thus the icons are on in window mode.

In terminal mode, the program cannot read the font of the terminal.
Thus the icons are off. Set `icons = true` when the terminal uses a
Nerd Font. Set `icons = false` to remove the icons in window mode.

## File colors

A file group is a set of files with one color. The icon groups are the
built-in file groups. The user adds file groups in the config.

The panels and the preview panel select the color of a name in this
order:

1. A broken link: Crit.
2. A hidden entry: Muted.
3. A directory: `dir`. A link, also a link to a directory: `symlink`.
4. The first `[[file_group]]` of the config with a pattern that matches
   the name.
5. An executable file: `exec`.
6. The icon group of the name or of the extension, when the file colors
   are on.
7. Other files: FG.

The key `file_colors` in the section `[panel]` turns steps 4 and 6 on or
off. The default is on in the lsd style and off in the classic style.

Each entry `[[file_group]]` of the config adds a file group:

| Key | Value | Default |
|---|---|---|
| `name` | The name of the group. The name of an icon group uses the color of that icon group. | Necessary. |
| `pattern` | The patterns of the file names. The syntax is the syntax of `[open]`. | Necessary. |
| `color` | `#rrggbb`. | The color of the icon group with the same name, else FG. |

Example:

    [[file_group]]
    name = "notes"
    pattern = "*.md;*.org;*.txt"
    color = "#f5c2e7"

    [[file_group]]
    name = "image"
    pattern = "*.kra;*.xcf"

The second entry adds patterns to the icon group `image`. A bad pattern
or a bad color is a config error. The file groups do not change the
icons.

## Panel style

The section `[panel]` of the config selects the panel style. The
classic style has the columns Name, Ext, Size and Date. The lsd style
uses the colors of lsd. lsd is a version of `ls` with colors and icons.
It has the Apache 2.0 license.

The lsd style keeps the columns of the classic style. It changes only
the colors. The size uses the size colors, the date uses the date
colors and the name uses the file colors. See "Columns of the lsd
style". The key `columns` adds the columns of `lsd -l`. Without this
key, the columns do not change.

| Key | Value | Default |
|---|---|---|
| `style` | `"classic"` or `"lsd"`. | `"classic"` |
| `columns` | The columns of `lsd -l` in the lsd style, in order. The names are `permissions`, `user`, `group`, `size`, `date`, `git` and `name`. | No list. The classic columns. |
| `permissions` | `"text"`, for example `rwxr-xr-x`, or `"octal"`, for example `0755`. | `"text"` |
| `size` | `"short"`, for example `4.2K`, or `"bytes"`, for example `4,301`. | `"short"` |
| `date` | `"absolute"`, for example `2026-11-27 14:05`, or `"relative"`, for example `2 hours ago`. | `"absolute"` |
| `file_colors` | `true` or `false`. See "File colors". | `true` for lsd, `false` for classic. |

A list of `columns` that is not empty must contain `name` one time. An unknown column
name is a config error. The key `columns` and the keys `permissions`,
`size` and `date` apply only to the lsd style. A reload of the config
changes the style immediately.

Example:

    [panel]
    style = "lsd"
    columns = ["permissions", "size", "date", "git", "name"]
    date = "relative"

### Columns of the lsd style

| Column | Content | Colors |
|---|---|---|
| `permissions` | The type and the permissions. | `perm_read` for `r`, `perm_write` for `w`, `perm_exec` for `x`, `s` and `t`, `perm_none` for `-`. Octal text uses `perm_read`. |
| `user` | The name of the owner. The number when the name is not known. | `user` |
| `group` | The name of the group. The number when the name is not known. | `group` |
| `size` | The size. Directories show `-`. | `size_none` for 0 bytes and directories, `size_small` below 1 MiB, `size_medium` below 1 GiB, `size_large` for other sizes. |
| `date` | The time of the last change. | `date_hour` for less than one hour, `date_day` for less than one day, `date_old` for older times. |
| `git` | The Git status of the entry. Two characters: the index and the work tree. | See "Git status". |
| `name` | The icon, the name and the link target, for example `lib -> /usr/lib`. | The color of the name. A broken link target uses `link_broken`. |

The name column uses the width that the other columns do not use. When
the panel is too narrow, the program removes columns from the left
until the name has 12 columns. The parent row `..` shows only the
name. A click on the header of `size`, `date` or `name` changes the
sort order. The other headers have no sort order.

Entries from SFTP and FTP have no owner names. They show the numbers,
or `-` when the server does not send them. Entries in archives show
`-`.

The relative date uses these forms: `now`, `N minutes ago`,
`N hours ago`, `N days ago`, `N months ago` and `N years ago`. A time
in the future shows the absolute date. A month has 30 days. A year has
365 days. The text uses the singular for 1, for example `1 hour ago`.
A letter of the file type in the permissions, for example `d`, uses
`perm_none`. The module `owner` reads `/etc/passwd` and `/etc/group`
and does not use the name service. A user that only a network service
knows shows as a number.

### Git status

The column `git` shows only when the key `columns` contains it. The
program finds the Git repository of the directory of a local tab.
A job reads the status in a background task with the crate `gix`. The
panel shows the column `git` when the job is complete. The job runs
again after each read of the directory. A directory outside a
repository shows an empty column.

| Text | Meaning | Color |
|---|---|---|
| `--` | No change. | `git_clean` |
| `N` | New file. | `git_new` |
| `M` | Changed file. | `git_modified` |
| `D` | Deleted file. | `git_deleted` |
| `R` | Renamed file. | `git_renamed` |
| `I` | Ignored file. | `git_ignored` |
| `C` | Conflict. | `git_conflict` |

The first character is the status in the index. The second character is
the status in the work tree. A directory shows the most important
status of its entries. The order is conflict, deleted, changed,
renamed, new, ignored and no change.

### Column colors

A theme gives the colors of the lsd columns. The optional table
`[column_colors]` of a theme file sets these colors. An unknown key is
an error.

| Color | Default |
|---|---|
| `perm_read` | OK |
| `perm_write` | Warn |
| `perm_exec` | Crit |
| `perm_none` | Dim |
| `user` | Mix of FG and Warn |
| `group` | Mix of FG and Muted |
| `size_none` | Dim |
| `size_small` | Mix of FG and Warn |
| `size_medium` | Mix of Warn and Crit |
| `size_large` | Warn |
| `date_hour` | OK |
| `date_day` | Mix of OK and Muted |
| `date_old` | Muted |
| `link_broken` | Crit |
| `git_clean` | Dim |
| `git_new` | OK |
| `git_modified` | Warn |
| `git_deleted` | Crit |
| `git_renamed` | Accent2 |
| `git_ignored` | Dim |
| `git_conflict` | Crit |

The lsd style uses the icons of lsd. The module `icon_lsd` of
`tuifile-core` has the tables of names and extensions of lsd. The
module selects the icon in the order of lsd:

1. A link, a socket, a pipe or a device: the icon of the kind.
2. The name of a file or a directory, in lower case.
3. The extension. The section `[file_icons]` comes before the table of
   lsd.
4. A directory, an executable file or a file: the icon of the kind.

The color of an icon is the color of its icon group. See "Icons". The
classic style keeps its icons. The built-in Nerd Font has all the icons
of lsd.

## File associations

Enter on a file opens the file with a program. The program finds the
program in this order:

1. The section `[open]` of the config. Each line gives a pattern and a
   command line. The first pattern that matches the name wins.
2. The default program of the system: `xdg-open`.

Example:

    [open]
    "*.pdf" = "zathura"
    "*.md;*.txt" = "hx"

The patterns use the same syntax as the patterns of `+` and `-`. The
program starts in a background task. The TUI does not stop. A command
that is not a graphical program runs in a terminal, as F4 does.

The program has a built-in list of graphical programs, for example
`zathura`, `mpv` and `firefox`. The list `gui_editors` of the config
adds to this list. A line with a bad pattern or an empty command shows
in the dialog of the config errors.

Alt+O opens the menu "Open with" for the cursor file. The menu does not
open for `..` or for a directory. The menu has these rows, in this
order:

1. Each association of `[open]` that matches the name. The row shows
   the command and the pattern. A star marks the first match. This is
   the default program.
2. The commands of the other associations. Each command shows one time.
3. `System default (xdg-open)`. When `xdg-mime` gives the desktop file
   of the default program, the row shows it.
4. `Other command…`. A dialog asks for a command line. The file is the
   last argument.
5. `Edit associations…`. This row opens the association editor.

Enter on a command opens the file with this command. A file in an
archive goes to a temporary directory first.

The association editor shows the lines of `[open]` in the order of the
config, as `pattern → command`. The lines that match the cursor file
have the accent color. The last line of the box shows the command that
opens the cursor file. Two dialogs add or change a line. The first
dialog asks for the pattern. The second dialog asks for the command.
The program shows an error and does not change the line in these cases.
The pattern is bad, the pattern exists, or the command is empty.
After each change, the program uses the new lines at once. It writes
the section `[open]` to the config file in a background task. The
program keeps the comments of the file. It does not change a file that
has a TOML error.

| Key | Function |
|---|---|
| Up, Down, Home, End | Select a line. |
| Insert or `a` | Add a line above the selected line. |
| Enter or `e` | Change the selected line. |
| Delete or `d` | Remove the selected line. |
| Esc or F10 | Close the editor. |

After milestone 6, a file in an
archive goes to a temporary directory before the program opens it.

## Archives

| Format | Crate or external tool | Read | Write |
|---|---|---|---|
| zip, jar, apk | `zip` | yes | yes |
| tar, tar.gz, tgz | `tar`, `flate2` (pure Rust backend) | yes | yes |
| tar.bz2 | `tar`, `bzip2` (pure Rust backend) | yes | yes |
| tar.xz, tar.lzma | `tar`, `lzma-rust2` or `lzma-rs` | yes | yes |
| tar.zst | `tar`, `ruzstd` to read, external `zstd` to write | yes | external |
| 7z | `sevenz-rust2` | yes | yes |
| gz, bz2, xz (one file) | as above, shown as an archive with one entry | yes | yes |
| rar | external `unrar` or `7z` | yes | no |
| iso, cpio, cab, deb, rpm and others | external `7z` or `bsdtar` | yes | no |

The program finds the format from the magic bytes first, then from the
extension. When an external tool is necessary and is not installed, show
a message that gives the name of the tool.

### Archives in the panel

Enter on an archive opens the archive in the panel. The title of the
panel shows the path of the archive file and the path in the archive.
Backspace at the root of the archive goes back to the directory of the
archive file. An archive in an archive opens in the same way.

| Key | Action in an archive |
|---|---|
| Enter on a file | Copy the file to a temporary directory. Then open the copy with the file associations. |
| F3 | Show the file in the terminal viewer. |
| F5 | Copy the entries to a local directory. |
| F4, F6, F7, F8, Shift+F6 | Show an error. An archive is read-only. |

The copy from an archive writes the entries to a staging directory in
the target directory first. Then it moves them with `rename`. Thus the
conflict dialog and the rules in "Integrity of files" apply.

Alt+F5 packs the marked entries into a new archive. The default path is
in the directory of the other panel. The extension of the name gives
the format: zip, tar, tar.gz, tar.bz2, tar.xz, tar.zst or 7z. The job
writes a temporary file, calls `fsync` and renames the file.

## Viewer

The viewer is one program for all file types. tuifile starts it when
necessary. The two programs communicate through a Unix socket at
`$XDG_RUNTIME_DIR/tuifile-<pid>.sock`. Each message is one line of JSON,
for example `show`, `clear` or `quit`. The viewer stops when the socket
closes.

The module `ipc` of `tuifile-core` has the protocol. These are the
messages:

| Message | Function |
|---|---|
| `show` | Show a location. The field `focus` asks for the keyboard focus. |
| `clear` | Show an empty window. |
| `colors` | Use the colors of the theme of tuifile. |
| `quit` | Stop the viewer. |

A location in a message is a chain of paths. The first path is a
local path. Each next path is a path in the archive of the previous
path.

The viewer reads files through the VFS of `tuifile-core`. Thus it can
show files in archives without extraction.

| Type | Previewer | External tool |
|---|---|---|
| Text and code | `syntect`, line numbers, search, `chardetng`, the encoding menu | |
| Markdown | `egui_commonmark` | |
| JSON, TOML, YAML | Formatted text | |
| Images | `image`, `resvg` for SVG, EXIF data | `libheif` for HEIC and AVIF |
| PDF | `hayro` | `pdftoppm` |
| Video | Thumbnails and metadata | `ffmpegthumbnailer`, `ffprobe`, `mpv` to play |
| Audio | Tags and cover art with `lofty` | |
| Fonts | Sample text with `ab_glyph` | |
| Archives | List of entries | |
| Directory | Number of entries, total size | |
| Other files | Hex view | |

The user can add previewers in the config. See "Previewers from the
config".

Load each file in a background thread. A new `show` message stops the
load of the previous file. Read large text files with `memmap2` and an
index of the lines.

### Previewers from the config

Each entry `[[preview]]` of the config is one previewer. It runs a
command and shows its text or image output. The viewer reads the config
in the loader thread for each file. Thus a change of the config has
effect at the next file.

Example:

    [[preview]]
    pattern = "*.docx;*.odt"
    command = "pandoc -t plain %f"
    output = "text"
    timeout = 10

    [[preview]]
    pattern = "*.xcf"
    command = "convert %f[0] png:-"
    output = "image"
    timeout = 30

| Key | Value | Default |
|---|---|---|
| `pattern` | The patterns of the file names. The syntax is the syntax of `[open]`. | Necessary. |
| `command` | The command line. | Necessary. |
| `output` | `"text"` or `"image"`. | `"text"` |
| `timeout` | The time limit in seconds, from 1 to 3600. | 10 |

Rules for the command:

- A shell does not run the command. The program splits the command line
  in words. Single quotes and double quotes group a word. A backslash
  keeps the next character.
- The placeholder `%f` is the path of the file. It can be a part of a
  word, for example `--in=%f`. The path always stays one argument. Thus
  a name with spaces, quotes or `;` is safe. `%%` is a percent sign.
- When the command has no `%f`, the path is the last argument. The
  section `[open]` does the same.
- A file in an archive goes to a temporary file first. The limit is
  512 MiB.

The first previewer that matches the file name wins. It has priority
over the built-in previews. The viewer stops the command when the time
limit ends. It reads at most 64 MiB of output.

Output `"text"`: the viewer decodes the output as text and removes the
ANSI escape sequences. The text view shows it with line numbers and the
search. Output `"image"`: the output is the bytes of an image file. The
image view shows it.

The top bar shows the command of the previewer. When the command is
missing, is too slow, ends with an error or gives a bad image, the
viewer shows the built-in preview. A note names the command and the
problem. A bad entry in the config shows as a config error.

### Keys of the viewer, part 3

These keys of the viewer apply in focused mode and in follow mode.

| Key | Action |
|---|---|
| `e` / F8 | Open the encoding menu of a text file. |
| `l` | Show or hide the line numbers. |
| `r` | Turn the image 90 degrees clockwise. |
| Shift+`r` | Turn the image 90 degrees counterclockwise. |
| `]` / Alt+Right | Show the next file in the directory. |
| `[` / Alt+Left | Show the previous file in the directory. |

The encoding menu shows "Automatic" and a list of encodings, for
example UTF-8, UTF-16LE, UTF-16BE, windows-1252, ISO-8859-15,
windows-1251, KOI8-R, Shift_JIS, EUC-JP, GBK, Big5 and EUC-KR. Up and
Down select an encoding. Enter loads the file again with the encoding.
Esc closes the menu. "Automatic" uses the detection: the byte order
mark, then UTF-8, then `chardetng`. The top bar shows the encoding. The
selection applies to the file until the viewer shows a different file.

The line numbers are on at the start. The selection stays for the next
files.

The rotation applies to images and to the cover art of audio files. The
rotation adds to the EXIF orientation. The rotation is 0 for each new
file. The viewer does not change the file.

The next file and the previous file come from the directory of the
current file, in the order of the names. The viewer reads the directory
in the loader thread. It skips directories. It skips hidden files when
the current file is not hidden. The list does not go past the first
file or the last file. In an archive, the directory is the directory in
the archive. The panel cursor does not move. In follow mode, the next
move of the panel cursor shows the file of the cursor again.

### Clipboard

The program uses the Wayland clipboard through `wl-clipboard-rs`. The
compositor must support the protocol `ext-data-control` or
`wlr-data-control`. Ctrl+C and Ctrl+X write the formats `text/uri-list`,
`x-special/gnome-copied-files` and plain text. Ctrl+V reads these
formats. Then it opens the copy or move dialog. Thus the rules in
"Integrity of files" apply.

### Text inputs

The text inputs of all dialogs have a text selection and the text
clipboard. These keys apply in a dialog:

| Key | Function |
|---|---|
| Shift+Left, Shift+Right | Extend the selection by one character. |
| Shift+Home, Shift+End | Extend the selection to the start or to the end. |
| Ctrl+A | Select all the text. |
| Ctrl+C, Ctrl+Insert | Copy the selection. Without a selection, copy all the text. |
| Ctrl+X, Shift+Delete | Cut the selection. Without a selection, cut all the text. |
| Ctrl+V, Shift+Insert | Paste the text of the clipboard. |

A click puts the text cursor at the mouse. A drag selects text. A
double click selects a word. A typed character or a paste replaces the
selection.

The command line has the same keys, but not Ctrl+A, Ctrl+C, Ctrl+X and
Ctrl+V. These keys stay with the entries of the panel.

The program keeps the last copied text. A paste uses this text when
the Wayland clipboard is not available, for example over SSH. In
terminal mode, a paste of the terminal goes into the text input. A
paste of paths without a text input is a drop of files.

### Follow mode and focused mode

F9 starts or stops follow mode. In follow mode, the viewer shows the
cursor entry of the active panel. The viewer does not get the keyboard
focus. The status bar shows "Follow". When the viewer stops, follow
mode stops.

Shift+F3 shows the cursor entry in focused mode. The viewer asks the
compositor for the keyboard focus. Esc or `q` in the viewer stops the
viewer.

tuifile starts the viewer with the first message. It looks for the
program `tuifile-view` in the directory of `tuifile` first, then in
`PATH`.

On Sway, the user can use a rule for the window, for example:

    for_window [app_id="tuifile-view"] floating enable
    no_focus [app_id="tuifile-view"]

The rule `no_focus` is necessary for follow mode. Without it, Sway gives
the keyboard focus to the new viewer window.

## Search

### Find files

Alt+F7 opens the find dialog. The search starts in the directory of the
active panel. The dialog has these fields:

| Field | Function | Default |
|---|---|---|
| Template | The name of a search template. The buttons "Load" and "Save" use it. | Empty |
| Name | The patterns of the file names. The syntax is the syntax of `+` and `-`. | `*` |
| Text | Text in the content of the file. Lower-case text ignores the case. Empty text finds all files. | Empty |
| Hexadecimal | The text is hexadecimal bytes, for example `7f 45 4c 46`. The case of the bytes is important. | Off |
| Without the text | Find the files that do not contain the text. | Off |
| Size | `>N` and `<N`, for example `>10K <2M`. The units K, M, G and T use the key `size_base`. Only files match. | Empty |
| Age | `>N` and `<N` for the age of the last change, for example `<7d`. The units are `s`, `m` (minutes), `h`, `d`, `w` and `y`. | Empty |
| Permissions | Nine characters in the form of `ls`, for example `rwxr-x---`. The character `?` matches all values. Three octal digits, for example `755`, are also correct. | Empty |
| Depth | The maximum depth. The entries in the start directory have the depth 1. Empty has no limit. | Empty |

Tab and Shift+Tab move between the fields and the buttons. Enter starts
the search. The dialog is a form dialog. The focus moves through the
fields and then through the buttons. The buttons are "Find", "Load",
"Save" and "Cancel".

### Search templates

A search template keeps the values of all fields of the find dialog
except the template name. The state file keeps the templates. The find
dialog shows the names of the templates.

- "Save" keeps the fields with the name in the field "Template". A
  template with the same name changes.
- "Load" opens the find dialog again with the values of the template.
  An unknown name gives an error in the status bar.
- "Save" with the name and an empty field "Name" removes the template.

The module `find` of `tuifile-core` does the search in a background
thread. These rules apply:

- The search goes into each subdirectory. It does not follow symbolic
  links to directories.
- The name patterns apply to files and to directories. The text search
  applies only to regular files.
- The text search reads each file in blocks. A match can cross the end
  of a block. The search stops at the first match in a file.
- The search sends the results in batches. A stop flag stops the
  search immediately.
- An error on a directory or a file does not stop the search. The
  result tab shows the number of errors.
- The search operates in all VFS types: local directories, archives
  and servers. `find::run` walks a local tree in a blocking thread.
  `find::run_vfs` walks the tree of a different VFS with `read_dir` and
  `open_read`. The two functions use the same filters.
- On a server, the text search reads each file through the network.
  This can be slow.

The search opens a new result tab in the inactive panel. That panel
becomes the active panel. The result tab is a normal tab. Double
Commander does the same with "Feed to listbox". The results show in the
tab while the search continues.

The VFS of a result tab is `SearchVfs` in `tuifile-core`. The location
of the tab is this VFS and the start directory. The name of each entry
is the path relative to the start directory, for example `src/main.rs`.
A join of the location and a name gives the real location in the VFS
of the start directory. Thus the file operations use the real paths.
The result tab of an archive or a server has the same rules as the
archive or the server. For example, F5 from an archive extracts.

The panel title shows the name patterns, the text, the start directory,
the number of results and the state: searching, done or stopped. The
label in the tab bar is "Search". The tab shows all results. The option
for hidden files does not apply to results.

| Key | Action in a result tab |
|---|---|
| Esc | Stop the search. The results stay. When the command line has text, Esc clears the command line. |
| Enter on a directory | Open the real directory in the tab. Alt+Left goes back to the results. |
| Enter on a file, F3, F4 | Open, view or edit the real file. |
| Backspace, `..` | Open the start directory in the tab. |
| F5, F6 | Copy or move the entries to the other panel. The target name is the file name, not the relative path. |
| F8, Shift+F8 | Move the entries to the trash or delete them. Delete does not follow links. |
| Shift+F6 | Rename the entry in its real directory. The input line shows only the file name. |
| Ctrl+S | The quick filter. It matches the full relative path. |
| `+`, `-` | Mark with a pattern. The pattern applies to the file name. |
| Ctrl+W | Close the tab. The search stops. |

These rules apply:

- The search stops when no tab shows it. Examples: Ctrl+W closes the
  tab, or the tab opens a different directory.
- A new read of a result tab does not walk the tree again. Ctrl+R, the
  watcher and the end of a job read the metadata of each result again.
  The tab drops the results that do not exist now. The read occurs in
  a background thread.
- The watcher sees only changes in the start directory. A change deeper
  in the tree shows after Ctrl+R or after a job.
- Two results with the same file name go to the same target. The copy
  gives a conflict. It does not overwrite the first file.
- A result tab cannot be the target of F5, F6 or Ctrl+V. The program
  shows an error. Double Commander also refuses it.
- F7, Ctrl+M and Shift+F2 show an error in a result tab. Alt+F5 shows
  an error when two entries have the same file name.
- The state file keeps the start directory for a result tab. After a
  new start, the tab shows the start directory.
- After a rename, the tab keeps the new name. A rename while the search
  runs can show the entry two times.

### Quick filter

Ctrl+S opens the quick filter of the active panel. A line in the bottom
border of the panel shows the filter text. Text keys and Backspace
change the filter. The panel shows only the entries that match the
filter, with a fuzzy match. The entry `..` always shows. The order of
the entries does not change.

| Key | Action |
|---|---|
| Up / Down / Page Up / Page Down / Home / End | Move the cursor in the filtered list. |
| Enter | Keep the filter and close the filter line. The other keys of the panel then operate on the filtered list. |
| Esc | Remove the filter and close the filter line. |

The filter stays until the user removes it or opens a different
directory. Ctrl+S on a panel with a filter opens the filter line again.
Marks apply only to the entries that show. The keys that set or remove
marks change only the entries that show. A command uses only the marked
entries that show. The state file does not keep the filter. The filter
line shows in the bottom border at the left. It uses the accent color
while it is open and the muted color when the filter is kept.

### Stash

The stash is a list of entries from different directories and from
different VFS types. It is in memory. The state file does not keep it.
The stash uses `SearchVfs` with a list of real locations. The name of
each entry is the full text of its location, for example
`/home/a/x.txt` or `sftp://u@h/srv/y`.

| Key | Action |
|---|---|
| Alt+A | Add the marked entries, or the cursor entry, to the stash. This also operates in a result tab. |
| Alt+S | Show the stash in the active panel. When a tab of the active panel shows the stash, that tab becomes active. Otherwise a new tab opens. |
| Alt+Delete | In the stash tab, remove the marked entries, or the cursor entry, from the stash. The files do not change. |

The menu "Commands" has the same three choices. These rules apply:

- The stash tab is a result tab. The rules of the result tab apply. For
  example, F5, F6, F8, Shift+F8 and Alt+F5 operate on the real entries.
  The stash cannot be the target of F5 or F6.
- The label in the tab bar is "Stash". The panel title shows "Stash"
  and the number of entries.
- An entry that does not exist now does not show. It stays in the list.
  Alt+Delete removes it.
- When all entries are local, the stash tab is a local directory for
  the file operations. When one entry is in an archive or on a server,
  the stash tab is read-only, as an archive is. F5 to a local panel
  then extracts the entries.
- Backspace in the stash tab does nothing. The stash has no parent.
- The state file keeps the home directory for a stash tab.

## Multi-rename

Ctrl+M opens the multi-rename dialog for the marked entries. When no
entry has a mark, the dialog uses the cursor entry. The dialog covers
the panels. The top part has the fields. The bottom part shows each old
name and its new name.

| Field | Function | Default |
|---|---|---|
| Name pattern | The pattern of the new name. | `[N].[E]` |
| Search | Text to find in the new name. | Empty |
| Replace | The text that replaces each match of Search. | Empty |
| Regex | When it is on, Search is a regular expression. Replace can use `$1`. | Off |
| Case | Keep, lower, upper or first letter upper. | Keep |
| Counter | The start, the step and the number of digits of `[C]`. | `1`, `1`, `1` |

The name pattern can have these placeholders:

| Placeholder | Value |
|---|---|
| `[N]` | The name without the extension. |
| `[N2-5]` | The characters 2 to 5 of the name without the extension. The first character is 1. |
| `[E]` | The extension, without the dot. |
| `[C]` | The counter. |
| `[P]` | The name of the parent directory. |
| `[D]` | The modification date, `YYYY-MM-DD`. |
| `[[` / `]]` | The characters `[` and `]`. |

The extension is the text after the last dot of the name. A dot at the
start of the name does not start an extension, so `.bashrc` has no
extension. Directories use the same rule as files. `[N2-5]` uses
characters (Unicode scalar values). `[N3]` is one character and `[N3-]`
goes to the end of the name. The program clips a range that is outside
the name. A range that starts at 0 is an error. A `[` without `]` and an
unknown placeholder are errors. The list shows the error message.

When the extension is empty, the program removes a dot that is directly
before `[E]` in the name pattern. This rule applies to the last dot of a
literal text only. The default name pattern `[N].[E]` uses it. `[D]` is
empty when the modification time is not known.

The program applies the name pattern, then Search and Replace, then Case.
Plain Search replaces each match with Replace. An empty Search does
nothing. Case "first letter upper" changes the first character of the
whole name to upper case and all other characters to lower case. The
counter of the first entry is the start value. The counter of each next
entry adds the step. Each change of a field updates the list
immediately.

The list shows a new name in the Crit color in these cases:

- The name is empty, is `.` or `..`, has `/` or a null character, or is
  longer than 255 bytes.
- The old name is not UTF-8. The name pattern cannot use it.
- Two entries get the same new name.
- The new name is the name of an entry that the dialog does not
  rename.

When one of these problems occurs, the button "Rename" is disabled.
Tab and Shift+Tab move between the fields and the buttons. Space
changes Regex and Case. In a text field, Space is a character. Up, Down,
Page Up and Page Down scroll the list. Esc and F10 close the dialog.
Enter pushes the button "Rename" when it is enabled. The button
"Rename" is also disabled when no name changes or when a field of the
counter is not a number. A pattern error shows in the Crit color under
the fields. The multi-rename dialog does not operate in an archive. In
an archive, the program shows an error dialog.

The targets are the marked entries that show in the panel. When no
marked entry shows, the target is the cursor entry. The entry `..` is
never a target. After a job without a skip or a stop, the panel loses
all marks. The cursor goes to the new name of the cursor entry. When a
job leaves an entry under a temporary name, a dialog shows its path.

Ctrl+M and Enter send the same code in a terminal without the kitty
keyboard protocol. In such a terminal, Ctrl+M does not open the dialog.
Bind the action `multi_rename` to another key in the section `[keys]`.

The rename is a job in the job queue. These rules apply:

- Each rename uses `renameat2` with `RENAME_NOREPLACE`. A rename never
  replaces a file.
- When a new name is the old name of a different entry, the job renames
  that entry first. A cycle of names uses a temporary name
  `.tuifile-<random>.rename` in the same directory.
- An error shows the error dialog: retry, skip, skip all or stop.
- After a stop or a fatal error, the job gives each temporary name its
  old name again. When a completed rename of the same cycle occupies
  that name, the job undoes that rename first.
- A pair that waits for a skipped pair fails with an error, because the
  old name is not free. The job does not replace it.
- The job calls `fsync` on the directory one time, at the end.

## Directory compare

Shift+F2 compares the active tabs of the two panels. A dialog asks for
the method of the compare.

| Button | A file gets a mark when |
|---|---|
| Time | It is not in the other panel, or it is newer by more than 2 seconds. |
| Size | It is not in the other panel, or the size is different. |
| Content | It is not in the other panel, or the size is different, or the content is different. |

The compare uses the names of the entries. It does not go into
subdirectories. A directory gets a mark only when it is not in the
other panel. The compare removes all old marks in the two panels.

A file and a directory with the same name get a mark in both panels.
A symbolic link is an entry. The compare uses the link and not its
target. Two links are equal when their targets have the same text. The
compare marks only the entries that show. A quick filter or hidden
entries can hide a marked entry.

The compare of the names, the times and the sizes occurs in a
background task. The method Content reads the files in a job. The
progress dialog shows the job. The job reads the files through the VFS.
Thus the compare also operates in archives. The job compares the bytes
of the two files block by block. It stops at the first different block.
A hash cannot stop early, thus the job does not use BLAKE3. A file that
the job cannot read gets a mark in both panels. The job counts the
error and continues. The status bar shows the number of errors.

At the end, the status bar shows the number of marked entries in each
panel. When no file is different, the status bar shows "The directories
are equal".

## Synchronization

The synchronization makes two directory trees equal. It compares the
directories of the active tabs of the two panels, with all
subdirectories. A preview shows a sync action for each entry. The user
can change each sync action. Then the sync job copies and deletes the
entries.

Ctrl+F2 opens the sync dialog. The action is `synchronize`. The menu
Commands has the choice "Synchronize directories" after "Compare
directories". Double Commander has the same choice in its menu
Commands. Ctrl+F2 has no function in Double Commander.

### Sync dialog

| Field | Default | Function |
|---|---|---|
| Compare by | Time | Time, Size or Content. The rules of "Directory compare" apply. |
| Direction | Both | Left to right, Right to left or Both. |
| Delete the entries that are not in the source | Off | Only for one direction. The sync job deletes the extra entries in the target. |
| Include subdirectories | On | Compare the subdirectories too. When off, the sync uses only the entries of the two directories. A delete of a directory then removes only an empty directory. |
| Filter | `*` | Patterns with `;` between them. Only the files that agree with a pattern take part. A pattern with `!` at the start removes the files that agree with it. Directories always take part. |
| Hidden entries | On | Include the entries with a name that starts with `.`. |
| Verify after the copy | Off | Compare the BLAKE3 hash of the source and the target of each copy. |

The field Delete has no effect for the direction Both. The dialog
shows only the directions that the panels allow. A panel with an
archive can only be the source. When an archive is in the target
panel, the dialog shows an error. With an archive in a panel, only one
direction is available. The search tab, the trash and the panels of
the same directory give an error. A panel directory that contains the
other panel directory also gives an error. The sync job does the same
check again with the paths after it resolves the links. When the check
fails, the job does not write or delete.

### Tree walk

The tree walk reads the two trees in a background task. It does not
run in the UI thread. The status bar shows "Reading directories" and
the number of entries. Esc stops the tree walk.

Each tree walk uses `Vfs::read_dir` through the VFS of the panel. Thus
the walk operates with a local directory, an archive, SFTP and FTP.
The new module `tuifile-core/src/sync.rs` has the walk:

    pub async fn walk(vfs: Arc<dyn Vfs>, root: &Path,
        opts: &WalkOptions, ctl: &Control) -> Result<Tree, OpError>

`Tree` maps each relative path to its `Entry`. The walk does not
follow links. A link is an entry. The walk does not go into a
directory that does not agree with the filter. An error in a
subdirectory does not stop the walk. The walk keeps the relative path
in `Tree::errors`. The preview shows such a path with the sync action
"Error". The two walks run at the same time.

### Sync plan

The sync plan is a pure function. It does no file system operations.
Thus the tests do not need files.

    pub fn plan(left: &Tree, right: &Tree, opts: &SyncOptions)
        -> SyncPlan

`SyncPlan` has one `SyncRow` for each relative path in the two trees,
in the order of the paths. A `SyncRow` has the relative path, the
left entry, the right entry, the state and the `SyncAction`.

| `SyncAction` | Function |
|---|---|
| `CopyRight` | Copy the left entry to the right side. Replace the right entry. |
| `CopyLeft` | Copy the right entry to the left side. Replace the left entry. |
| `DeleteRight` | Delete the right entry. |
| `DeleteLeft` | Delete the left entry. |
| `None` | Do nothing. |

The function `compare::judge` of the directory compare gives the state
of each pair of entries. Make it public as `compare::judge_pair`.
`plan` uses these rules:

1. Equal entries get `None`.
2. An entry on one side only gets a copy to the other side when the
   direction allows it. Otherwise it gets `None`. With the option
   Delete, an entry only in the target gets a delete.
3. With one direction, a different entry gets the copy in that
   direction. The age of the entry has no effect.
4. With the direction Both and the method Time, the newer file gets a
   copy to the other side.
5. With the direction Both and the method Size or Content, a different
   file is a conflict. The method gives no newer side.
6. A file and a directory with the same path are a conflict.
7. A conflict gets `None`. The user selects the sync action in the
   preview.
8. A directory on one side only gets one row. The sync job copies the
   full directory. The rows of its entries do not show.
9. A delete of a directory has one row. The rows of its entries do
   not show. The sync job deletes only the entries that the tree walk
   finds with the filter and the option Hidden entries. It does not
   delete the other entries. See "Sync job".

The method Content needs the content of the files. The function
`plan` marks such pairs with the state "Check". After `plan`, a
background job compares the content with `ops::compare::run_compare`.
It reads the files through the VFS. The report of the job has two
lists. The list `differ` has the indices of the files that are
different or that the job could not read. The list `errored` has the
indices of the files that the job could not read. Then `sync::apply_content` changes the state and
the sync action of each pair. A file in `errored` gets the sync
action "Error".

### Preview

The preview is a full screen in place of the two panels. Each row
shows the left name, the left size, the left time, the sync action,
the right time, the right size and the right name. The sync action
shows as a symbol:

| Symbol | Meaning |
|---|---|
| `→` | `CopyRight` |
| `←` | `CopyLeft` |
| `×→` | `DeleteRight` |
| `←×` | `DeleteLeft` |
| `=` | Equal |
| `!` | Conflict |
| `?` | Error |

The theme gives a color to each arrow.

| Key | Function |
|---|---|
| Up, Down, Page Up, Page Down, Home, End | Move the cursor. |
| Right | Set `CopyRight` on the cursor row, or on the marked rows. |
| Left | Set `CopyLeft`. |
| Space | Set `None`. |
| Delete | Set the delete of the target side. The direction gives the side. With Both, ask for the side. |
| Insert | Set or remove the mark of the cursor row. |
| 1 to 5 | Show or hide the rows: equal, copy right, copy left, delete, conflict. Equal rows are hidden at the start. The action of a row gives its group first. Thus an equal row with a delete is in the group delete. |
| F5, Enter | Start the sync job. A confirm dialog shows the number of copies, deletes and bytes. |
| Esc, F10 | Close the preview. Do not change files. |

A sync action that is not possible is not available. For example, an
archive side cannot get a copy or a delete. A delete of a directory
and a copy into the same directory cannot be in one plan. The last
action that the user sets stays. The preview sets the other action to
`None`. The status bar shows the number of actions that the preview
set to `None`. The preview stays open
while the sync job runs. At the end, the preview reads the two trees
again.

### Sync job

The sync job is the new `JobSpec::Sync` in `tuifile/src/ops.rs`. It
runs in the job queue like the other jobs. It has the device of the
target. With the direction Both, the device is the device of the
right panel. The function is:

    pub fn run_sync(rt: &Handle, job: &SyncJob, ctl: &Control,
        h: &mut dyn Handler) -> Report

It is in `tuifile-core/src/ops/sync.rs`. `SyncJob` has these data:
the two roots as `Location`, the rows of the plan, the option Verify
and the `WalkOptions` of the tree walk. The job ignores
rows with the sync action `None` or `Error`. The job uses these engines
and does not copy their code:

| Source and target | Engine |
|---|---|
| Local to local | `ops::run::run_transfer` with `Mode::Copy` |
| Archive or remote to local | `ops::upload::run_download` with `Mode::Copy` |
| Any VFS to remote | `ops::upload::run_upload` with `Mode::Copy` |
| Delete on local | `remove_rel`, one entry, not recursive |
| Delete on remote | `Vfs::remove_file` and `Vfs::remove_dir`, one entry |

The sync job groups the copies by the target directory and by the
direction. It calls the engine one time for each group. The sync job
gives its own handler to the engine. This handler answers each
conflict of a planned copy with "Overwrite" when the target did not
change after the tree walk. Thus a replacement obeys the rules of
"Integrity of files". The handler adds the progress of all engine
calls. The new method `Handler::confirm_delete` asks the user for the
question of rule 2. The default answer is "Stop".

These rules keep the data safe:

1. Do all copies first. Do the deletes after all copies are complete.
2. When a copy fails or the user skips it, do not do the deletes. The
   job asks the user: "Delete anyway" or "Stop". A skipped conflict
   of a changed target is also a skipped copy.
3. Before a replacement and before a delete, read the metadata of the
   target again. When the size, the time or the type changed after the
   tree walk, ask the user. Before a replacement, the choices are
   "Overwrite", "Skip", "Skip all" and "Stop". Before a delete, the
   question is "The entry changed. Delete it?" and the choices are
   "Delete", "Skip", "Skip all" and "Stop". The choice "Overwrite all"
   counts as "Overwrite" for one entry. A delete of an entry that has a
   different type, for example a file that is now a directory or a
   link, gives an error. It never deletes the new entry. A directory
   is removed only when the preview has a directory at the same path. The job reads
   the metadata of each entry again just before its delete. After the
   answer "Delete", the job reads the metadata again. A change during
   the question gives a new question. After "Retry" in an error
   question, the job checks the entry again with the last state that
   the user approved. The delete of a file or a link is
   not recursive. On a remote VFS, some replies do not prove that a
   directory is gone. An example is the 550 reply of vsftpd, which is
   the same for a missing and a denied directory. Then the
   job asks. After "Retry", it reads the metadata again. A tree delete
   compares each directory with its approved state before its remove.
   The job compares a directory with its approved state before its
   first remove in it and after each question. A remove in a directory
   changes its time. Thus the job reads the state of the directory again
   before a question, before it goes to the next directory and at the
   end. It does not read the state for each file, because each read can
   be a round trip to a server. Another program can replace a directory
   during the removes without a question. Then the job does not find the
   change. A change in a directory by another program gives a question
   before the remove of the directory.
4. Never write to an archive. Never delete in an archive.
5. Never follow a link in a delete.
6. A delete of a directory does not remove the entries that the filter
   or the option Hidden entries excluded. The job reads the tree of the
   directory with the same `WalkOptions`, with subdirectories. It
   deletes only the files and the links of this tree. Then it removes
   each directory of the tree, from the deepest to the first, only when
   the directory is empty. A directory with an excluded entry stays.
   The job gets the entries of the preview below the directory. It
   deletes only these entries. An entry that another program added
   after the preview stays. A changed entry gets the question of rule
   3. When the walk has no subdirectories, the preview has no entries
   below the directory. Then the job deletes no entry below it. It
   removes the directory only when the directory is empty. A delete
   of a directory includes the deletes of the preview entries below it
   on the same side. Thus a changed entry gets one question, and the
   answer "Skip" keeps it.
7. Write each copy to a temporary file, then rename it. The engines
   do this.
8. A stop removes the temporary files. Entries that are complete
   stay. The preview shows the new state after the job.
9. Before the first copy, check the plan. Refuse a root in a result
   tab or in the stash. Refuse a local or remote root that is gone or
   that is not a directory. The root of an archive is in the
   archive file. Thus only this file must exist. Refuse two roots where
   one root contains the other. The check removes `.` and `..` from the
   paths. Two remote roots with the same server are on one file
   system. For local roots, the job also compares the device and
   inode of each root with the parents of the other root. It compares
   the paths in the file systems from `/proc/self/mountinfo`. Thus a
   bind mount cannot hide an overlap. The check keeps the bytes of the
   paths in the mount table. A later mount can hide an earlier mount.
   Thus the check gets the ID of the visible mount of each root from
   `statx`. Without this ID, the check follows the parent of each mount.
   The check reads the IDs before and after the read of the table. Then
   it reads the table again. When the IDs or the table change, or when
   the table does not list an ID, the table is old. Then the job does not start. When the visible mount is not
   known, the job does not start. When the
   mount table is not available, or when no mount contains a root, the
   job does not start. This can occur in a container without `/proc`.
   Refuse a
   delete of a directory with a copy into the same directory. Then the
   job does no write and no delete.
10. With Verify, a local copy uses `check_content` of
    `ops::run::Options`. A remote copy reads the target again and
    compares the BLAKE3 hash with the hash of the source.

An error gives the error dialog with retry, skip, skip all and stop.
The handler of the job queue shows it. The job list shows the sync
job with the name "Sync" and the two roots.

### Limits

- The sync does not keep a database of an earlier sync. Thus the
  sync cannot know that the user deleted a file on one side. With the
  direction Both, it copies the file back.
- The sync does not lock the files. Do not change the trees while the
  sync job runs. Rule 3 finds most changes.
- The method Time uses a tolerance of 2 seconds. FTP servers can give
  times with less precision.
- The tree walk keeps all entries in memory. A tree with one million
  entries needs approximately 300 MiB.
- The sync does not copy the owner to a remote VFS.
- The copy of a directory that is only in the source copies all of its
  content. The filter and the option Hidden entries have no effect on
  it.
- With Verify, a remote copy and a copy from an archive get the check
  only for a group without a skip.
- The tree walk keeps the time of an entry with a precision of one
  second. A change of a file that keeps the size and occurs in the same
  second is not visible to rule 3.
- Rule 3 reads the metadata of an entry, and then the delete uses the
  path of the entry. Another program can change the entry between
  these two steps. The time between them is short.
- The tests of the sync job do not stop the job in the middle of a
  file. The tests of the copy engines do this.
- The search tab and the trash are not available.

## Preview panel

Alt+Q shows or hides the preview panel. The preview panel replaces the
inactive panel. It shows the cursor entry of the active panel. Tab
makes the other panel the active panel. Then the preview panel moves to
the other side.

| Entry | Preview |
|---|---|
| Text file | The first lines of the text. Long lines do not wrap. |
| Binary file | The hex view. |
| Directory | The names of the first entries. |
| `..` | No preview. |

The top lines of the preview show the name, the size, the modification
time and the permissions. The preview reads a maximum of 1 MiB of a
file. The read occurs in a background task. A fast change of the
cursor does not show an old result. The mouse wheel scrolls the
preview. The state file keeps the state of the preview panel.

## Remote file systems

A remote VFS gives access to the files on a server. Milestone 10 adds
SFTP first, then FTP and FTPS.

| Protocol | Crate | URL |
|---|---|---|
| SFTP | `russh` with the `ring` backend, `russh-sftp` | `sftp://user@host:port/path` |
| FTP | `suppaftp` with the `tokio` feature | `ftp://user@host:port/path` |
| FTPS (explicit TLS) | `suppaftp` with `tokio-rustls-ring` | `ftps://user@host:port/path` |

All crates have the license MIT or Apache-2.0. The default ports are 22
for SFTP and 21 for FTP and FTPS. The default path is the home
directory of the user on the server.

### Connections

The section `[[connection]]` of the config keeps the connections. The
config does not keep passwords.

    [[connection]]
    name = "web server"
    url = "sftp://deploy@example.org/var/www"
    identity = "~/.ssh/id_ed25519"

The key `identity` is optional. It is the path of a private key file.

Ctrl+F opens the connection menu. The menu shows the connections of
the config and the entry "Quick connect". Enter on a connection opens
it in the active panel. "Quick connect" asks for a URL. Insert saves
the current remote location of the active panel as a new connection.
Delete removes the connection from the config. The program writes the
config with a temporary file and a rename. Ctrl+Shift+F closes the
remote VFS of the active panel. The panel goes back to the last local
directory of the tab.

### Open a connection

The connection opens in a background task. The status bar shows
"Connecting to host". The TUI does not stop. A connection that does not
open in 15 seconds gives an error.

SFTP uses these steps:

1. Read the host key of the server. Compare it with
   `~/.ssh/known_hosts`.
2. When the host is not in the file, show a dialog with the SHA256
   fingerprint of the key. The user accepts the key or stops. An
   accepted key goes into `~/.ssh/known_hosts`.
3. When the key is different from the key in the file, show an error.
   Do not connect. The user must correct the file.
4. Try the keys of the SSH agent (`SSH_AUTH_SOCK`).
5. Try the key `identity` of the connection. Then try
   `~/.ssh/id_ed25519`, `~/.ssh/id_ecdsa` and `~/.ssh/id_rsa`. A key
   with a passphrase asks for the passphrase in a dialog.
6. Ask for the password in a dialog. The dialog shows `*` for each
   character.

FTP sends the user and the password. The user `anonymous` does not
need a password. FTP sends the password as clear text. The password
dialog of FTP shows this warning. FTPS checks the certificate of the
server with the root certificates of `webpki-roots`.

An FTP connection has one command stream, and a file transfer uses it
until the transfer ends. For this reason the FTP VFS keeps a pool of
up to 8 logged-in connections to the server. A metadata operation
takes a connection from the pool and gives it back. A download and an
upload keep their own connection until the transfer ends. A directory
listing in a panel does not wait for a transfer. A reader that stops
before the end of the file, or a writer that stops before `finish`,
closes its connection. The pool does not use it again.

The program keeps a password only in memory, only while the program
runs. All tabs that show the same user, host and port use one
connection. When a connection is lost, the next operation opens it
again one time. Then it shows an error.

### Remote VFS in the panel

The title of the panel shows the URL, for example
`sftp://deploy@example.org/var/www`. The tab bar shows the name of the
directory. Backspace at the root does nothing.

| Key | Action on a remote VFS |
|---|---|
| Enter on a file | Download the file to a temporary directory. Then open the copy. |
| F3 | Show the file in the terminal viewer. |
| Shift+F3, F9 | Download the file to a temporary directory. Then show the copy in the viewer. The limit is 64 MiB. |
| F4 | Show an error. Use F5 to download the file first. |
| F5 / F6 | Copy or move to the inactive panel. Each direction is possible: remote to local, local to remote and remote to remote. |
| F7 | Make a directory. |
| F8, Shift+F8 | Delete permanently after a confirm dialog. A remote VFS has no trash. |
| Shift+F6 | Rename the cursor entry. |
| Ctrl+R | Read the directory again. |

The notify watcher does not watch a remote VFS. The program reads a
remote directory again after each job that changes it. Search,
multi-rename, the directory compare with content and Alt+F5 work only
in local directories. They show an error on a remote VFS.

The state file does not keep remote tabs. A remote tab starts in the
last local directory of the tab after a restart. The history keeps
remote locations while the program runs.

### Integrity of a remote write

A download uses the extract job. Thus the rules in "Integrity of files"
apply without a change.

An upload obeys these rules:

1. Write each file to a temporary file `.tuifile-<random>.part` in the
   target directory on the server.
2. After the write, call `fsync@openssh.com` when the SFTP server has
   it. FTP has no `fsync`.
3. Rename the temporary file to the final name with
   `posix-rename@openssh.com`. FTP and some SFTP servers do not have
   it. On these servers, an overwrite uses this procedure. Rename the
   old file to
   `.tuifile-<random>.old`, rename the new file, then delete the old
   file. The FTP VFS always uses this procedure. When the second
   rename fails, it renames the old file back. When this fails too,
   the error gives the path of the `.old` file.
4. Compare the size of the target with the size of the source before
   the rename. A different size is an error.
5. When the job fails or the user stops it, delete the temporary file.
6. A move to or from a remote VFS is a copy, then the removal of the
   source. Remove a source only after its copy is complete. A move in
   one connection uses rename.
7. A delete on a remote VFS does not follow links.
8. Copy the modification time and the permissions when the protocol
   can set them. SFTP can set both. FTP sets the time with `MFMT` when
   the server has it.

### Test servers

`cargo xtask demo-server <dir>` starts an SFTP server and an FTP
server on `127.0.0.1`. The servers give access to `<dir>`. They use
`russh` and `libunftp` and accept one test user. The user is `test`
and the password is `test`. The default ports are 2222 for SFTP and
2121 for FTP. The SFTP host key is in `target/tuifile-demo-hostkey`.
The key stays the same between runs, so the `known_hosts` entry stays
valid. The tests of the
remote VFS use the same servers in the process of the test.

## Command line and single-instance mode

### Command line options

    tuifile [OPTIONS] [PATH...]

| Option | Function |
|---|---|
| `-L PATH`, `--left PATH` | Show PATH in the left panel. |
| `-R PATH`, `--right PATH` | Show PATH in the right panel. |
| `-P SIDE`, `--active-panel SIDE` | Make the panel SIDE the active panel. SIDE is `left` or `right`. |
| `-T`, `--new-tab` | Open each path in a new tab. |
| `-c`, `--client` | Send the paths to the tuifile that runs. |
| `--new-instance` | Start a new tuifile. Do not send the paths. |

The first PATH goes to the active panel. The second PATH goes to the
inactive panel. With `-T`, each PATH opens in a new tab of the active
panel. More than two paths without `-T` is an error.

A PATH can be a directory or a file. For a file, the panel shows the
directory of the file and puts the cursor on the file. tuifile makes
each PATH absolute with the current directory of the start.

Without a PATH, `-L` and `-R`, tuifile shows the directories of the
last run.

### Single-instance mode

The config key `single_instance` sets the single-instance mode. The
default is `false`.

Each tuifile makes the instance socket when no other tuifile has it.
The path is `$XDG_RUNTIME_DIR/tuifile-instance.sock`. The rules of
the IPC socket apply to its directory.

A start sends its paths to the instance socket when one of these
conditions is true:

- The option `-c` is set.
- The config has `single_instance = true` and `--new-instance` is not
  set.

When the send is successful, the start stops with exit code 0. When
no tuifile answers, the start continues as a new tuifile.

The message is one line of JSON: the paths, the active panel and the
value of `-T`. The answer is one line `ok`. The limit of a message is
64 KiB. The tuifile that runs uses the same rules as a start. It
checks each path in a background task. It ignores a path that does
not exist and shows a message in the status bar.

A socket file that no process accepts is old. A new tuifile removes
it and makes the socket again.

Limits:

- A Wayland program cannot make its own window active. The window of
  the tuifile that runs does not come to the front.
- When two programs start at the same time, they can both start as a
  new tuifile.

## Inline rename

Shift+F6 and F2 rename the cursor entry in the panel. The name cell
of the cursor row becomes a text input. The text is the full name. The
cursor of the text is before the extension.

The keys of a text input apply. Enter renames the entry. Esc stops the
rename. A click outside the name cell stops the rename. A click in the
name cell moves the text cursor. A double click selects a word. A drag
selects text.

All text inputs have these keys for words:

| Key | Action |
|---|---|
| Ctrl+Left / Ctrl+Right | Move the text cursor one word. |
| Ctrl+Shift+Left / Ctrl+Shift+Right | Extend the selection one word. |
| Ctrl+Backspace / Ctrl+Delete | Remove the word before or after the text cursor. |

A word is a sequence of letters and digits. Other characters, for
example a dot or a dash, separate words. The rules of
the rename dialog apply: the same checks, the same errors and the same
job. On a remote VFS, the inline rename uses the remote rename.

The action `rename_dialog` opens the rename dialog. It has no key.
The menu "File" uses the inline rename.

## Milestones

| No. | Milestone |
|---|---|
| 0 | Prepare the repository: workspace, documents, `doclint`, Git hook. |
| 1 | Make the TUI skeleton: two panels, navigation, sort orders, hidden files, the phosphor theme, the status bar and the function key bar. |
| 2 | Add marks and the file operations: copy, move, delete, make directory and rename. Add the job queue, the progress dialog, the conflict dialog and the trash. |
| 3 | Add the mouse support, the terminal viewer (F3), the editor (F4) and the command line. |
| 4 | Add the config, the keymap changes, all themes and a theme menu. |
| 5 | Add tabs, the hotlist, the history and the swap of the panels. Add the file associations: Enter opens a file. |
| 6 | Add archives to the VFS. First the pure Rust formats, then the external tools. Add Alt+F5. |
| 7 | Add the viewer, version 1: the window, IPC, follow mode, focused mode, text, images, hex and archives. Add the clipboard (`wl-clipboard-rs`), "open with" and the association editor. |
| 8 | Add the viewer, version 2: PDF, Markdown, audio, video, fonts and previewers from the config. |
| 9 | Add the search (`nucleo`), multi-rename, the directory compare and the preview panel. |
| 10 | Add SFTP, then FTP. |
| 11 | Find the known critical bugs and CVEs of Midnight Commander and Double Commander. Check tuifile for each problem. Fix the problems. Add a test for each fix. |
| 12 | Add releases. `cargo xtask release` builds the binaries and uploads a release to Gitea. `cargo xtask push` pushes and then makes a release. The version is `0.1.N`. N is the number of commits after the tag `v0.1.0`. |
| 13 | Add drag and drop. The user can drop files on a panel, drag files from a panel to other programs and drag files between the panels. |
| 14 | Add icons from a Nerd Font in front of the names. |
| 15 | Add file operations: split and combine files, secure delete, the copy options and the size units of 1000 or 1024. |
| 16 | Add the job queue, part 2. Add the job list, pause and continue, the order of jobs, more than one queue and jobs that run at the same time. |
| 17 | Add the synchronization of directories. |
| 18 | Add the stash and the search, part 2. |
| 19 | Add the display in the style of lsd, the file colors by pattern and the viewer, part 3. |
| 20 | Add the single-instance mode, the command line options for the start paths and the inline rename (issue 3). |

`docs/BACKLOG.md` gives the content of milestones 15 to 20. Write the
steps of a milestone in `docs/STATUS.md` when the milestone starts.
The research for MTP is not part of a milestone. An agent can do it
between two milestones.

Each milestone ends with a UAT. The user tests the look and feel. The
milestone is complete only when the user approves the UAT. `AGENTS.md`
gives the procedure.
