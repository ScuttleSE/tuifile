# UAT 15: Issue 2, the menu bar and the settings

| Subject | Value |
|---|---|
| Milestone | None. Issue 2 on Gitea. |
| Commit | `7ffe5d9` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Do tests 1 to 9 in window mode. Do test 10 with `--terminal`. Move
`~/.config/tuifile/config.toml` to a safe location before test 7.
Put it back after test 9.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Look at the first row of the screen. | The menu bar shows "File Mark Commands Show Configuration Help". The first letter of each title has the accent color. The panels start on the second row. | |
| 2 | Push Esc. | The menu File opens immediately below its title. It has a border. Each choice shows its key at the right, for example "F5" at "Copy". | |
| 3 | Push Right and Left. Push Right on "Help". | The next menu or the previous menu opens. Right on "Help" opens "File". | |
| 4 | Open the menu Show. Push Down to "Hidden files". Push Enter. | The menu bar closes. The panels show or hide the hidden files. | |
| 5 | Push Esc. Push Esc again. Push F10. Push F10 again. | Esc opens the bar and Esc closes it. F10 closes an open bar. F10 with no open bar quits. | |
| 6 | Start the program again. Click the title "Mark". Click "Mark all". Click a title, then click a panel. | The click opens the menu Mark. "Mark all" marks the entries. A click outside the menu closes it. | |
| 7 | Open the menu Configuration. Select "Edit config file". | The editor opens `config.toml`. The file has examples in comments. | |
| 8 | In the editor, write `editor = "nano"` and the section `[file_icons]` with `"txt" = "audio"`. Save the file. Close the editor. | The status bar shows "Reloaded the config file". The `.txt` files show the audio icon. F4 on a file starts `nano`. | |
| 9 | Look at a file with the extension `m4b`. Make one with `touch /tmp/tuifile-uat/book.m4b` if necessary. | The file has the audio icon. | |
| 10 | Start `target/release/tuifile --terminal /tmp/tuifile-uat`. Push Esc. Open a menu with the mouse. | The menu bar operates as in window mode. Esc opens the bar without a delay. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the menu bar open immediately? | |
| Layout | Are the menu bar and the menus clear? Are the names of the choices clear? | |
| Colors | Is the menu bar easy to read in two or more themes? | |
| Keys | Are Esc, the arrows, Enter and the letters correct in the menus? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

| No. | Problem | Change | Commit |
|---|---|---|---|
| C1 | In window mode, the rows below the open menu move to the left. The rows of the panels move to the left. | The window draws each symbol that is not ASCII as a run of its own. Thus an icon from the fallback font cannot move the text after it. The user approved the change. | `65ca2c5` |
