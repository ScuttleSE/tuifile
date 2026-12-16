# Status

| Subject | Value |
|---|---|
| Current milestone | 20 is complete. Next step: UAT 18. Then select the next milestone with the user. |
| Latest handoff | `docs/handoff/0114-review-22-group-n.md` |

[Gitea milestone 22](https://git.hemmalab.se/scuttle/tuifile/issues?milestone=22)
lists the findings of the code review after milestone 20.
The [plan for pull requests](REVIEW-22.md) gives the order and tests.
Groups A through M are complete. Gitea merged [PR 91](https://git.hemmalab.se/scuttle/tuifile/pulls/91).
Group N for issues 85 and 86 is in review on `fix/review-22-sync-3`. Read the [group N handoff](handoff/0114-review-22-group-n.md).
Then group O on `fix/review-22-upload-3` for issue 92.
An implementation agent reads the [implementation handoff](handoff/0113-implementation-agent.md) and the
[implementation instructions](REVIEW-22.md#instructions-for-the-implementation-agent).
A reviewer reads the [reviewer handoff](handoff/0112-reviewer.md) and the
[reviewer instructions](REVIEW-22.md#instructions-for-the-independent-reviewer).

## Milestones

| No. | State |
|---|---|
| 0 | Complete |
| 1 | Complete |
| 2 | Complete |
| 3 | Complete |
| 4 | Complete |
| 5 | Complete |
| 6 | Complete |
| 7 | Complete |
| 8 | Complete |
| 9 | Complete |
| 10 | Complete |
| 11 | Complete |
| 12 | Complete |
| 13 | Complete |
| 14 | Complete |
| 15 | Complete |
| 16 | Complete |
| 17 | Complete |
| 18 | Complete |
| 19 | Complete |
| 20 | Complete |

`docs/BACKLOG.md` gives the content of milestones 15 to 20.

## Steps of milestone 20

The command line options, the single-instance mode and the inline
rename (Gitea issue 3). Read the sections "Command line and
single-instance mode" and "Inline rename" in `docs/PLAN.md` before
each step.

| Step | Content | State |
|---|---|---|
| 20.1 | `docs`: the design of the command line options, the single-instance mode and the inline rename. | Complete |
| 20.2 | `tuifile-core`: the module `instance`. The request, the instance socket, the send and the path check. Tests. | Complete |
| 20.3 | `tuifile`: the parser of the command line, the key `single_instance` and the instance socket task. The request opens the paths. Tests. | Complete |
| 20.4 | `tuifile`: the inline rename (F2, Shift+F6) and the action `rename_dialog`. Tests. | Complete |
| UAT 25 | The user tests milestone 20. `docs/uat/25-single-instance-inline-rename.md`. Change C1 (text field keys and mouse) is done. | Approved |

## Steps of milestone 19

The lsd style, the file colors and the viewer, part 3. Read the
sections "File colors", "Panel style" and "Keys of the viewer, part 3"
in `docs/PLAN.md` before each step.

| Step | Content | State |
|---|---|---|
| 19.1 | `docs`: the design of the file colors, the lsd style and the viewer, part 3. | Complete |
| 19.2 | `tuifile-core`: the owner of an entry, the file groups, `[panel]`, `[[file_group]]`, `[column_colors]` and the Git status. Tests. | Complete |
| 19.3 | `tuifile`: the lsd style in the panels, the file colors and the Git status job. Tests. | Complete |
| 19.4 | `tuifile-view`: the encoding menu, the line numbers, the rotation and the next file. Tests. | Complete |
| UAT 24 | The user tests milestone 19. `docs/uat/24-lsd-style-viewer-3.md`. Changes C1 and C2 are done. | Approved |

## Steps of milestone 18

The stash and the search, part 2. Read the sections "Search" and
"Stash" in `docs/PLAN.md` before each step.

| Step | Content | State |
|---|---|---|
| 18.1 | `docs`: the design of the search filters, the templates and the stash. | Complete |
| 18.2 | `tuifile-core`: the filters for size, age and permissions, the depth, hexadecimal bytes, files without the text and `find::run_vfs`. Tests. | Complete |
| 18.3 | `tuifile-core`: `SearchVfs` in all VFS types and the stash. Tests. | Complete |
| 18.4 | `tuifile`: the new fields of the find dialog, the search in archives and on servers, and the search templates. Tests. | Complete |
| 18.5 | `tuifile`: the stash actions, the stash tab and the menu choices. Tests. | Complete |
| UAT 23 | The user tests milestone 18. `docs/uat/23-stash-search-2.md`. | Approved |

## Steps of milestone 17

Synchronization of directories. Read the section "Synchronization" and
the section "Integrity of files" in `docs/PLAN.md` before each step.

| Step | Content | State |
|---|---|---|
| 17.1 | `docs`: the design of the synchronization. | Complete |
| 17.2 | `tuifile-core`: the tree walk, `sync::plan`, `sync::apply_content` and the filter. Tests of the plan without files. | Complete |
| 17.3 | `tuifile-core` and `tuifile`: `ops::sync::run_sync` and `JobSpec::Sync`. Integrity tests: deletes after copies, a changed target, a stop, an archive as source, links. Review by Opus. The review is complete. | Complete |
| 17.4 | `tuifile`: the action `synchronize` (Ctrl+F2), the menu choice, the sync dialog and the preview. | Complete |
| UAT 22 | The user tests milestone 17. `docs/uat/22-synchronization.md`. | Approved |

## Steps of milestone 16

Job queue, part 2. Read `docs/BACKLOG.md`, the section "Job queue,
part 2", and the section "Integrity of files" in `docs/PLAN.md` before
each step. These rules apply:

- Each new job goes to the end of queue 1. "Start now" runs a job
  immediately. UAT 21 changed this rule. The job list can move a job
  that waits to queue 1 to queue 9.
- The key `jobs_per_device` in the config gives the limit of jobs that
  run at the same time on one disk or one server. The default is 2.
- A pause applies at the next check of the stop signal. Thus a paused
  job keeps its files in a correct state.

| Step | Content | State |
|---|---|---|
| 16.1 | `tuifile-core`: pause and continue in `Control`. Tests. | Complete |
| 16.2 | `tuifile` and `tuifile-core`: the job queue with jobs that run at the same time, more than one queue, the order, pause and the device limit. The config key `jobs_per_device`. Tests. Review by Opus. | Complete |
| 16.3 | `tuifile`: the job list dialog (F12). Questions of more than one job. | Complete |
| 16.4 | `tuifile`: the button "Start now" in the dialogs of copy, move, delete and trash. | Complete |
| UAT 21 | The user tests milestone 16. `docs/uat/21-job-queue-2.md`. Change C1 (queue by default) is done. | Approved |

## Steps of milestone 15

File operations. Read `docs/BACKLOG.md` and the section "Integrity of
files" in `docs/PLAN.md` before each step. The user selected these
rules:

- Split, combine and secure delete are only in the menu. They have no
  keys.
- The default base of the size units is 1024. The units are K, M and G
  for the two bases.

| Step | Content | State |
|---|---|---|
| 15.1 | `tuifile-core` and `tuifile`: the key `size_base` (1000 or 1024) in the config. The panels, the status bar, the dialogs and the job progress use it. Tests. | Complete |
| 15.2 | `tuifile-core` and `tuifile`: the copy options in the dialogs of F5 and F6. Rename with a pattern, keep the owner, the permissions and the times, links. Integrity tests. Review by Opus. | Complete |
| 15.3 | `tuifile-core` and `tuifile`: split and combine as jobs, with a checksum file. Menu choices. Integrity tests. Review by Opus. | Complete |
| 15.4 | `tuifile-core` and `tuifile`: secure delete as a job. The number of passes. A warning for SSDs and copy-on-write file systems. Menu choice. Tests. | Complete |
| UAT 20 | The user tests milestone 15. `docs/uat/20-file-operations-2.md`. | Approved |

## Steps of milestone 14

Icons from a Nerd Font. The user selected these rules:

- In window mode, the icons are on. The window has a built-in Nerd Font.
- In terminal mode, the icons are on only with `icons = true`.
- Each type of file can have its own color.

| Step | Content | State |
|---|---|---|
| 14.1 | `tuifile-core`: the module `icon` and the key `icons`. `tuifile`: the icons in the panels and the preview panel. The Nerd Font in the window. Tests. | Complete |
| UAT 14 | The user tests the icons. `docs/uat/14-icons.md`. | Approved |

## Steps of milestone 13

Drag and drop. The user selected these rules:

- The compositor for the tests is Sway.
- A drop on a panel uses the modifiers of Double Commander. The
  default operation is copy.
- A drag to a different program offers only copy.
- In terminal mode, a paste of paths is a drop on the active panel.

winit 0.30 has no drag and drop on Wayland. Thus tuifile must use the
Wayland data device on the connection of winit.

| Step | Content | State |
|---|---|---|
| 13.0 | Docs: window mode is the default. Record milestone 13. | Complete |
| 13.1 | Spike: bind `wl_data_device` on the connection of winit in Sway. Log the drop events. Start one test drag. Record the result. | Complete |
| 13.2 | `docs/PLAN.md`: the section "Drag and drop", the actions and the glossary terms. | Complete |
| 13.3 | `tuifile`: drop on a panel. The target from the pointer, the modifiers, the job queue. Tests. | Complete |
| 13.4 | `tuifile`: drag from a panel to a different program with `text/uri-list`. Copy only. Review by Opus. | Complete |
| 13.5 | `tuifile`: drag between the two panels. Tests. | Complete |
| 13.6 | `tuifile`: in terminal mode, a paste of paths is a drop. Tests. | Complete |
| UAT 13 | The user tests drag and drop in Sway. `docs/uat/13-drag-and-drop.md`. | Approved |

## Steps of milestone 12

Read `docs/RELEASE.md` before each step. Step 12.1 writes it.

| Step | Content | State |
|---|---|---|
| 12.1 | `xtask` and `tuifile`: `cargo xtask release`. The version from Git and `--version` with the commit. The release build, the archive and the checksum. The tag, the release notes and the upload to Gitea. `docs/RELEASE.md`. Tests. | Complete |
| 12.2 | `xtask`: `cargo xtask push`. A push makes a release. A push that changes only documents does not. `AGENTS.md` tells agents to use it. | Complete |
| 12.3 | The first release `v0.1.0`. The user checks it on Gitea. | Complete |
| UAT 12 | The user tests the releases. `docs/uat/12-releases.md`. | Approved |

## Steps of milestone 11

Read `docs/audit.md` and the section "Integrity of files" in
`docs/PLAN.md` before each step. Set the state of each row in
`docs/audit.md` when you do its check.

| Step | Content | State |
|---|---|---|
| 11.1 | `docs/audit.md`: the known bugs and CVEs of MC and DC, the class of each problem, the area of tuifile and the check. | Complete |
| 11.2 | `tuifile`: control characters in names. Row A1. Tests. | Complete |
| 11.3 | `tuifile` and `tuifile-view`: external commands, temporary files and the IPC socket. Rows A2 to A4, A21 and A22. Tests. | Complete |
| 11.4 | `tuifile-core` and `tuifile-view`: archives and bad files. Rows A5 to A7 and A23. Tests with bad archives and bad files. | Complete |
| 11.5 | `tuifile-core`: copy, move, delete, trash and rename. Rows A8 to A15. Integrity tests. Review by Opus. | Complete |
| 11.6 | `tuifile-core`: remote file systems, dependencies and optional parts. Rows A16 to A20. Tests. | Complete |
| UAT 11 | The user tests the fixes that change the look or the behavior. `docs/uat/11-audit.md`. | Approved |

## Steps of milestone 10

Read the sections "Remote file systems" and "Integrity of files" in
`docs/PLAN.md` before each step.

| Step | Content | State |
|---|---|---|
| 10.1 | `tuifile-core`: the write functions of the VFS trait, the URL of a location, the URL parser and the section `[[connection]]` of the config. The SFTP test server. Tests. | Complete |
| 10.2 | `tuifile-core`: the SFTP VFS. Host keys, the authentication, read access and write access. Tests with the test server. | Complete |
| 10.3 | `tuifile`: Ctrl+F, the connection menu, quick connect, the host key dialog and the password dialog. The panel on a remote VFS. F3, Enter, the viewer and the state file. Ctrl+Shift+F. | Complete |
| 10.4 | `tuifile-core` and `tuifile`: the upload job, move, F7, F8 and Shift+F6 on a remote VFS. Integrity tests. Review by Opus. | Complete |
| 10.5 | `tuifile-core`: the FTP and FTPS VFS. The FTP test server and `cargo xtask demo-server`. Tests. | Complete |
| UAT 10 | The user tests the look and feel of milestone 10. `docs/uat/10-sftp-ftp.md`. | Approved |

## Steps of milestone 9

Read the sections "Search", "Multi-rename", "Directory compare" and
"Preview panel" in `docs/PLAN.md` before each step.

| Step | Content | State |
|---|---|---|
| 9.1 | `tuifile-core`: the module `find`. The walk, the name patterns, the text search, the stop flag and the batches. The fuzzy match with `nucleo-matcher`. Tests. | Complete |
| 9.2 | `tuifile`: Alt+F7. The find dialog and the result window with the fuzzy filter. Enter goes to the result. F3 shows it. UAT 09 replaced the window with a result tab. | Complete |
| 9.3 | `tuifile`: Ctrl+S. The quick filter of the panel. | Complete |
| 9.4 | `tuifile-core`: the multi-rename name patterns, the check of the new names and the rename job with the order and the temporary names. Integrity tests. Review by Opus. | Complete |
| 9.5 | `tuifile`: Ctrl+M. The multi-rename dialog with the list of the new names. | Complete |
| 9.6 | `tuifile-core` and `tuifile`: Shift+F2. The directory compare with time, size and content. | Complete |
| 9.7 | `tuifile`: Alt+Q. The preview panel. The state file keeps its state. | Complete |
| UAT 09 | The user tests the look and feel of milestone 9. `docs/uat/09-search-rename-compare.md`. Change 1 (result tab) is done. The user approved R1 to R11. | Approved |

## Steps of milestone 8

Read the section "Viewer" in `docs/PLAN.md` before each step.

| Step | Content | State |
|---|---|---|
| 8.1 | `tuifile-view`: Markdown with `egui_commonmark`. Formatted JSON, TOML and YAML. Split `load.rs` into one module for each file type. Tests. | Complete |
| 8.2 | `tuifile-view`: PDF with `hayro`. `pdftoppm` when `hayro` cannot show a page. Keys for the next page and the previous page. | Complete |
| 8.3 | `tuifile-view`: audio tags and cover art with `lofty`. Fonts with sample text and `ab_glyph`. | Complete |
| 8.4 | `tuifile-view`: video thumbnails with `ffmpegthumbnailer`, metadata with `ffprobe`. A key plays the video with `mpv`. A message gives the name of a missing tool. | Complete |
| 8.5 | `tuifile-core` and `tuifile-view`: previewers from the config. A pattern gives a command. The viewer shows the text or image output. A time limit stops the command. | Complete |
| 8.6 | `tuifile-view`: large text files with `memmap2` and a line index. The search in a background thread. The EXIF orientation of images. | Complete |
| UAT 08 | The user tests the look and feel of milestone 8. `docs/uat/08-viewer-2.md`. | Approved |

## Steps of milestone 7

Read the sections "Viewer" and "File associations" in `docs/PLAN.md`
before each step.

| Step | Content | State |
|---|---|---|
| 7.1 | `tuifile-core`: the IPC protocol. The messages, the socket path and the location chain. Tests. | Complete |
| 7.2 | `tuifile-view`: the window, the IPC client and the load in a background thread. Text with `syntect`, images, hex, archives and directories. | Complete |
| 7.3 | `tuifile`: the start of the viewer. F9 starts and stops follow mode. Shift+F3 opens the viewer in focused mode. | Complete |
| 7.4 | `tuifile`: the clipboard with `wl-clipboard-rs`. Ctrl+C, Ctrl+X, Ctrl+V and Alt+C. | Complete |
| 7.5 | `tuifile`: the menu "open with" (Alt+O) and the association editor. The program writes the config safely. | Complete |
| UAT 07 | The user tests the look and feel of milestone 7. `docs/uat/07-viewer.md`. | Approved |

## Steps of milestone 6

Read the sections "Archives" and "Integrity of files" in
`docs/PLAN.md` before each step.

| Step | Content | State |
|---|---|---|
| 6.1 | `tuifile-core`: the archive VFS. Read access to zip, tar, tar.gz, tar.bz2, tar.xz, tar.zst, 7z, gz, bz2, xz and zst. The format detection. Tests. | Complete |
| 6.2 | `tuifile`: Enter opens an archive as a directory. Backspace at the root of the archive goes back. F3 reads through the VFS. Enter on a file in an archive extracts it to a temporary directory and opens it. Write operations in an archive show an error. | Complete |
| 6.3 | `tuifile`: F5 copies from an archive to a local directory. The extract job uses a staging directory and the copy engine. | Complete |
| 6.4 | `tuifile-core`: read access to rar, iso, cpio, cab, deb, rpm and others with `7z` or `bsdtar`. A message gives the name of a missing tool. | Complete |
| 6.5 | `tuifile`: Alt+F5 packs the marked entries into a new archive. The pack job writes a temporary file, calls `fsync` and renames it. | Complete |
| UAT 06 | The user tests the look and feel of milestone 6. `docs/uat/06-archives.md`. | Approved |

## Steps of milestone 5

Read the sections "Keymap" and "File associations" in `docs/PLAN.md`
before each step.

| Step | Content | State |
|---|---|---|
| 5.a | `tuifile`: Enter on a file opens it with `xdg-open` in a background task. | Complete |
| 5.b | `tuifile-core` and `tuifile`: the section `[open]` of the config. A pattern gives a command line. | Complete |
| 5.1 | `tuifile`: tabs. Ctrl+T, Ctrl+W, Ctrl+Tab and Ctrl+Shift+Tab. The tab bar in the bottom border of the panel. The state file keeps the tabs. | Complete |
| 5.2 | `tuifile`: Ctrl+U swaps the panels. Ctrl+Left and Ctrl+Right open the cursor directory in the other panel. | Complete |
| 5.3 | `tuifile`: the history of each tab. Alt+Left and Alt+Right go back and forward. Alt+Down opens the history menu. | Complete |
| 5.4 | `tuifile`: the hotlist. Ctrl+D opens the hotlist menu. The user adds and removes directories. The state file keeps the hotlist. | Complete |
| UAT 05 | The user tests the look and feel of milestone 5. `docs/uat/05-tabs-hotlist-open.md`. | Approved |

## Steps of milestone 4

Read the section "Themes" in `docs/PLAN.md` before steps 4.1 and 4.4.

| Step | Content | State |
|---|---|---|
| 4.1 | `tuifile-core`: the theme types, the eight built-in themes and the theme TOML files. `tuifile` uses the core themes. | Complete |
| 4.2 | `tuifile-core` and `tuifile`: the config file `~/.config/tuifile/config.toml`. The theme, the editor lists and the terminal list. Errors in the config show in a dialog. | Complete |
| 4.3 | `tuifile`: the keymap changes from the section `[keys]` of the config. Key names and action names. | Complete |
| 4.4 | `tuifile`: the theme menu. A preview of each theme. The state file keeps the selected theme. The window mode uses the theme background. | Complete |
| UAT 04 | The user tests the look and feel of milestone 4. `docs/uat/04-config-themes.md`. | Approved |

## Steps of milestone 3

Read the section "Mouse" in `docs/PLAN.md` before steps 3.1 and 3.2.

| Step | Content | State |
|---|---|---|
| 3.1 | `tuifile`: mouse in the panels. The terminal and the window send mouse inputs. A click moves the cursor. A double click opens. A right click sets or removes the mark. The wheel scrolls. | Complete |
| 3.2 | `tuifile`: mouse on the column headers, the function key bar and the dialog buttons. | Complete |
| 3.3 | `tuifile`: the terminal viewer (F3). Text and hex, wrap, search, scroll with keys and wheel. The file loads in a background task. | Complete |
| 3.4 | `tuifile`: the editor (F4). Terminal mode stops the TUI and starts `$EDITOR`. Window mode starts `$EDITOR` in a terminal emulator. | Complete |
| 3.5 | `tuifile`: the command line. Text keys write in it. Enter runs the command in the directory of the active panel. | Complete |
| UAT 03 | The user tests the look and feel of milestone 3. `docs/uat/03-viewer-command-line.md`. | Approved |

## Steps of milestone 2

Read `docs/PLAN.md`, the section "Integrity of files", before steps 2.2
to 2.6.

| Step | Content | State |
|---|---|---|
| 2.1 | `tuifile`: marks. Insert, Space, `*` and Ctrl+A. The marked color. The marked entries in the status bar. | Complete |
| 2.2 | `tuifile-core`: the copy engine for local files. Temporary file, `fsync`, rename, reflink, `copy_file_range`, metadata, links, the check for a directory into itself. Integrity tests. | Complete |
| 2.3 | `tuifile`: the job queue in the `ops` module. Jobs in tokio tasks, progress messages, stop, errors with retry, skip, skip all and stop. Review by Opus. | Complete |
| 2.4 | `tuifile`: the dialogs. Confirm, input, progress and conflict. The same layout and keys for each dialog. | Complete |
| 2.5 | `tuifile`: F5 copy and F6 move. A move in one file system uses `rename`. Other moves copy, check, then remove the source. The free space check. The BLAKE3 check. | Complete |
| 2.6 | `tuifile`: F7 make directory, Shift+F6 rename, F8 trash, Shift+F8 delete. Delete does not follow links. | Complete |
| 2.7 | `tuifile`: `+` and `-` mark and unmark with a pattern. The `notify` watcher reads a directory again after a change. | Complete |
| UAT 02 | The user tests the look and feel of milestone 2. `docs/uat/02-file-operations.md`. | Approved |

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
| 02 | 2 | Approved |
| 03 | 3 | Approved |
| 04 | 4 | Approved |
| 05 | 5 | Approved |
| 06 | 6 | Approved |
| 07 | 7 | Approved |
| 08 | 8 | Approved |
| 09 | 9 | Approved |
| 10 | 10 | Approved |
| 11 | 11 | Approved |
| 12 | 12 | Approved |
| 13 | 13 | Approved |
| 14 | 14 | Approved |
| 15 | Issue 2 | Approved |
| 16 | Help screen and icon colors | Approved |
| 17 | Key trash, directory sizes, long names | Approved |
| 18 | Refresh in one step | Open. Do it after milestone 20. |
| 19 | Text selection and clipboard | Approved |
| 20 | 15 | Approved |
| 21 | 16 | Approved |
| 22 | 17 | Approved |
| 23 | 18 | Approved |
| 24 | 19 | Approved |
| 25 | 20 | Approved |
