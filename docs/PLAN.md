# Plan

This document gives the architecture and the milestones of tuifile.
`docs/STATUS.md` tells which milestone is the current milestone.

## Goal

tuifile is a terminal file manager for Linux. It has two panels, like
Midnight Commander and Double Commander. The default keymap is the keymap
of Double Commander. A second program, `tuifile-view`, shows files in a
Wayland window.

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

## Keymap

The default keymap is the keymap of Double Commander.

| Key | Action |
|---|---|
| Tab | Make the other panel the active panel. |
| Enter | Open the cursor entry. |
| Backspace | Open the parent directory. |
| Insert | Set or remove the mark of the cursor entry. Move the cursor down. |
| Space | Set or remove the mark. Calculate the size of a directory. |
| `+` / `-` / `*` | Mark with a pattern. Unmark with a pattern. Invert the marks. |
| Ctrl+A | Mark all entries. |
| F3 | Open the terminal viewer. An image opens in the viewer window when Wayland is available. |
| Shift+F3 | Open the file in the viewer in focused mode. |
| F4 | Edit the file with `$EDITOR`. |
| F5 / F6 | Copy or move to the inactive panel. |
| Shift+F6 / F2 | Rename the cursor entry. |
| F7 | Make a directory. |
| F8 / Shift+F8 | Move to the trash. Delete permanently. |
| Delete / Shift+Delete | Move to the trash. Delete permanently. |
| F9 | Start or stop follow mode of the viewer. |
| F10 / Ctrl+Q | Quit. |
| F12 | Show the progress dialog of the running job again. |
| Alt+F5 | Pack the marked entries into an archive. |
| Ctrl+C / Ctrl+X | Put the marked entries in the clipboard. A paste copies them or moves them. |
| Ctrl+V | Copy or move the files of the clipboard to the active panel. |
| Alt+C | Put the full paths of the marked entries in the clipboard as text. |
| Alt+F7 | Find files. |
| Ctrl+M | Open the multi-rename dialog. |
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
invert_marks mark_all mark_pattern unmark_pattern copy move
rename make_dir trash delete show_jobs edit view theme_menu
new_tab close_tab next_tab prev_tab swap_panels open_in_other
back forward history hotlist pack follow view_focused clip_copy
clip_cut clip_paste copy_paths open_with
```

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
| Click on a dialog button | Push the button. |

## Config

The config file is `~/.config/tuifile/config.toml`. When the variable
`XDG_CONFIG_HOME` is set, the directory is `$XDG_CONFIG_HOME/tuifile`.
Each key is optional. The program reads the file one time, before the
first frame.

| Key | Value | Default |
|---|---|---|
| `theme` | The name of the theme at the start. | The theme of the theme menu, then `phosphor`. |
| `editor` | The editor command line, for example `"hx"` or `"code -w"`. | `VISUAL`, then `EDITOR`, then `vi`. |
| `gui_editors` | More editors that have their own window. | The built-in list. |
| `terminals` | Terminal emulators to try before the built-in list. | The built-in list. |
| `[keys]` | Changes to the keymap. See "Keymap changes". | No changes. |
| `[open]` | File associations. See "File associations". | `xdg-open` for each file. |
| `[[preview]]` | Previewers of the viewer. See "Previewers from the config". | No previewers. |

When the config has `theme`, the theme menu does not change the theme
at the next start. Remove `theme` from the config to keep the selection
of the theme menu.

When the config file or a theme file has an error, a dialog shows the
errors at the start. The program then uses the defaults for the bad
file.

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
| Text and code | `syntect`, line numbers, search, `chardetng` | |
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

### Clipboard

The program uses the Wayland clipboard through `wl-clipboard-rs`. The
compositor must support the protocol `ext-data-control` or
`wlr-data-control`. Ctrl+C and Ctrl+X write the formats `text/uri-list`,
`x-special/gnome-copied-files` and plain text. Ctrl+V reads these
formats. Then it opens the copy or move dialog. Thus the rules in
"Integrity of files" apply.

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

Each milestone ends with a UAT. The user tests the look and feel. The
milestone is complete only when the user approves the UAT. `AGENTS.md`
gives the procedure.
