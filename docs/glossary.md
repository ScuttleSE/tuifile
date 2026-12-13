# Glossary

This document gives the terms of the project. Each term has one meaning.
All documents use these terms. Do not use the words in the column "Do not
use". The tool `doclint` finds these words.

## Terms

| Term | Meaning | Do not use |
|---|---|---|
| **panel** | One of the two file lists in the main window. Each panel has one or more tabs. | "pane" |
| **size base** | The number that gives the size units: 1000 or 1024. The config key `size_base` sets it. | "unit base" |
| **active panel** | The panel that gets the keys. The other panel is the inactive panel. | "focused pane" |
| **tab** | One directory view in a panel. A tab has a VFS, a path, a cursor, marks and a sort order. | |
| **entry** | One element of a directory: a file, a directory, a link or a special file. | "item", "node" |
| **cursor** | The highlighted entry in a tab. Commands use the cursor when no entries have a mark. | |
| **mark** | A selection of an entry for a command, for example a copy. The user sets a mark with Insert or Space. | |
| **marked entries** | All entries in a tab that have a mark. | |
| **command line** | The input line at the bottom of the main window. It runs shell commands in the directory of the active panel. | |
| **function key bar** | The line at the bottom of the main window that shows the functions of the keys F1 to F10. | "button bar" |
| **status bar** | The line that shows data about the cursor entry and the marked entries. | |
| **dialog** | A small window in the TUI that asks the user for data or for a decision. | "popup", "modal" |
| **action** | One operation that the user can start, for example `Copy`. A key, a menu or the command palette starts an action. | |
| **keymap** | The table that gives an action for each key. | "key bindings" |
| **help screen** | The window that lists the keys of the keymaps with the description of each action. The user filters the list with text. | "cheat sheet" |
| **command palette** | A dialog that lists all actions. The user finds an action by name. | |
| **job** | A file operation that runs in the background, for example a copy or an extraction. | |
| **job queue** | The part of the program that runs the jobs and sends progress data to the TUI. | |
| **queue** | A list of jobs in the job queue that run one after the other. There are nine queues. | |
| **placement** | The place of a job in the job queue: "now" or one of the queues. | |
| **job list** | The window that shows all jobs. F12 opens it. | "operations window" |
| **device** | The disk or the server on which a job does its work. The config key `jobs_per_device` limits the jobs on one device. | |
| **pause** | To stop a job for a time. The job continues when the user continues it. | |
| **conflict** | A condition where the target of a job already exists. A conflict dialog asks the user for a decision. | |
| **target pattern** | The pattern that gives the name of a target in a copy or a move, for example `*.bak`. `*` is the original name. | "rename pattern" |
| **copy options** | The fields of the copy and the move dialog: the target pattern and the checkboxes for the owner, the permissions, the times and the links. | |
| **part** | One piece of a file after a split. The name is the file name with a number, for example `name.001`. | "chunk", "volume" |
| **secure delete** | A delete that writes over the contents of each file before it removes the file. The menu choice is "Wipe (secure delete)". | "shred" |
| **pass** | One write over all the contents of a file in a secure delete. | |
| **copy-on-write file system** | A file system that writes changed data to new blocks and keeps the old blocks, for example btrfs or zfs. | "CoW" |
| **checksum file** | The file `name.blake3` that a split writes. It has the BLAKE3 hash of the full file and of each part. | "CRC file" |
| **checkbox** | A field of a dialog that is on or off. Space changes it. | "toggle", "tick box" |
| **temporary file** | A file with the name `.tuifile-<random>.part`. A job writes the data to it first. Then the job renames it to the final name. | |
| **stash** | A virtual list of entries from different directories and VFS types. The user does commands on all the entries together. | |
| **backlog** | The list of features for future milestones in `docs/BACKLOG.md`. | |
| **pattern** | A text with wildcards, for example `*.txt`, that selects names. A `;` separates patterns. | "mask" |
| **Nerd Font** | A font with many icon glyphs in the Unicode Private Use Area. tuifile uses it for the icons. | |
| **icon** | A glyph of a Nerd Font in front of the name of an entry. It shows the type of the entry. | |
| **icon group** | A set of icons that have the same color in a theme, for example `code` or `archive`. | |
| **progress dialog** | The dialog that shows the progress of the running job. | "progress bar window" |
| **trash** | The trash directory of the desktop (freedesktop.org standard). Delete moves entries to the trash. | "recycle bin" |
| **VFS** | Virtual file system. The interface that gives the same functions for local directories, archives and remote systems. | |
| **location** | A VFS and a path together. Each path in the program is a location. | |
| **archive** | A file that holds other files, for example a zip file. The user opens an archive as a directory. | |
| **archive VFS** | A VFS that shows the members of an archive as a tree of files. It is read only. | |
| **member** | One file, directory or link in an archive. | "item" |
| **pack** | To write files and directories to an archive. The pack runner does this job. | "compress" |
| **external tool** | A program that is not part of tuifile, for example `unrar`. tuifile uses an external tool only when no Rust crate can do the work. | |
| **window mode** | The default mode. tuifile shows the TUI in its own Wayland window. | |
| **terminal mode** | The mode that shows the TUI in a terminal. The option `--terminal` selects it. | |
| **viewer** | The program `tuifile-view`. It shows files in a Wayland window. | "lister", "preview app" |
| **terminal viewer** | The view in the TUI that shows a file as text or hex (F3). | |
| **previewer** | The part of the viewer that shows one file type, for example images. The user can add a previewer with a command in the config. | |
| **placeholder** | A code in a command line of the config or in a name pattern that the program replaces. `%f` is the path of the file. `[N]` is the old name. | |
| **fuzzy match** | A match where the characters of the filter occur in the name in the same order, but not always next to each other. | |
| **form dialog** | A dialog with more than one input line. Tab moves the focus through the fields and the buttons. | |
| **find dialog** | The dialog that Alt+F7 opens. It starts a search for files. | |
| **result tab** | A tab that shows the results of a search. The name of each entry is its path relative to the start directory. | "result window", "listbox" |
| **search template** | A saved set of the values of the find dialog. It has a name. The state file keeps it. | "search preset" |
| **stash tab** | A tab that shows the stash. It is a result tab. | |
| **quick filter** | A filter of the entries of the active panel. Ctrl+S opens it. | |
| **name pattern** | The pattern of the new names in the multi-rename dialog, for example `[N].[E]`. | |
| **multi-rename dialog** | The dialog that Ctrl+M opens. It gives new names to many entries. | |
| **directory compare** | The compare of the entries of the two panels. Shift+F2 starts it. | |
| **synchronization** | The operation that makes two directory trees equal. Ctrl+F2 starts it. | "sync" as a noun alone, "mirror" |
| **tree walk** | The read of all entries of a directory tree through a VFS. | "crawl", "traversal" |
| **sync action** | The operation of the synchronization for one relative path. It is a copy, a delete or nothing. | |
| **sync plan** | The list of the sync actions for all relative paths of the two trees. A pure function makes it. | |
| **sync dialog** | The dialog with the options of the synchronization. | |
| **sync preview** | The full screen that shows the sync action of each row. The user can change the sync actions there. | |
| **sync job** | The job that does the sync actions of a sync plan. | |
| **preview panel** | The panel that shows the cursor entry of the active panel. It replaces the inactive panel. | "quick view" |
| **follow mode** | A mode where the viewer shows the cursor entry of the active panel. The viewer does not get the keyboard focus. | |
| **focused mode** | A mode where the viewer shows one file and gets the keyboard focus. | |
| **theme** | A set of colors for the TUI and the viewer. | "skin", "color scheme" |
| **theme menu** | The list of themes that Alt+T opens. | |
| **base theme** | The built-in theme that gives the missing colors of a theme file. | |
| **config** | The settings file `~/.config/tuifile/config.toml`. | |
| **hotlist** | The list of directories that the user saved for fast access. | "bookmarks", "favorites" |
| **remote VFS** | A VFS that gives access to the files on a server through SFTP or FTP. The user can read and write. | |
| **connection** | The data that tuifile needs to open a remote VFS: the protocol, the user, the host, the port and the start path. | "site", "bookmark" |
| **menu bar** | The line at the top of the screen. It shows the titles of the menus. A menu opens as a list under its title. | "menubar", "menu line" |
| **menu choice** | One line in a menu of the menu bar. It has a label and an action. | "item" |
| **connection menu** | The list of connections that Ctrl+F opens. | "site manager" |
| **host key** | The public key of an SSH server. tuifile compares it with `~/.ssh/known_hosts`. | |
| **upload** | A copy to a remote VFS. | |
| **download** | A copy from a remote VFS to a local directory. | |
| **milestone** | One part of the plan in `docs/PLAN.md`. | |
| **step** | One part of a milestone. One session of an agent does one step. | |
| **UAT** | User acceptance test. A test of the look and feel by the user at the end of a milestone. | |
| **handoff** | A document that records the result of one step. The next agent reads it first. | |
| **release** | A version of tuifile that the user can download from Gitea. A release has a tag, release notes and two assets. | |
| **base tag** | The tag `vMAJOR.MINOR.0`. The commits after it give the patch number of the version. | |
| **asset** | A file that belongs to a release on Gitea, for example the archive. | "attachment" |
| **desktop entry** | A file that tells the desktop how to start a program, for example `tuifile.desktop`. The menu of the desktop shows the program. | "launcher" |
| **icon** | The image that the desktop shows for tuifile, for example in the menu and on the window. | |
| **architecture** | The type of processor that a program runs on, for example `x86_64` or `aarch64`. The name of the archive of a release contains it. | |
| **drag** | An operation where the user pushes the left button on entries and moves the pointer. | |
| **drop** | The end of a drag. The user releases the button on a drop target. | |
| **drop target** | The directory that gets the files of a drop. | |
| **bracketed paste** | A terminal mode that marks the start and the end of pasted text. | |
| **file group** | A set of files with one color in the panels. The icon groups are the built-in file groups. The config adds more. | "file class" |
| **panel style** | The set of columns and colors of the panels: classic or lsd. | "view mode" |
| **lsd style** | The panel style with the columns of `lsd -l`: permissions, user, group, size, date, Git status and name. | |
| **Git status** | The state of an entry in a Git repository, for example new, changed or ignored. | |
| **single-instance mode** | The mode in which a start of tuifile sends its paths to the tuifile that runs. The config key `single_instance` sets it. | |
| **instance socket** | The Unix socket of the tuifile that runs. Other starts send their paths to it. | |
| **inline rename** | A rename in the panel. The name cell of the cursor row becomes a text input. | |
| **encoding menu** | The menu of the viewer that selects the text encoding of a file. | |

## Words with a special use

- **show**: the program shows data. Do not use "display" as a verb.
- **start** and **stop**: for programs and jobs. Do not use "launch" or
  "kill".
- **open**: the user opens a directory, an archive or a file.
- **check**: to examine a thing and find errors. Do not use "verify" or
  "validate".
- **mark** and **unmark**: for entries. Do not use "select" for entries.
  Use "select" only for a choice in a dialog or a list.
