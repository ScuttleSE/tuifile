# UAT 07: the viewer, version 1

| Subject | Value |
|---|---|
| Milestone | 7: the viewer, version 1 |
| Commit | `b252fc3` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Use Sway or another compositor with the protocol `wlr-data-control`
or `ext-data-control`. GNOME does not support the clipboard tests.

Add these lines to the Sway config. Without `no_focus`, Sway gives the
keyboard focus to the viewer, and tuifile does not get the keys.

    for_window [app_id="tuifile-view"] floating enable
    no_focus [app_id="tuifile-view"]

The demo directory is `/tmp/tuifile-uat`. "Go to `view`" means: open
the directory `/tmp/tuifile-uat/view` in the active panel of tuifile.
Put the cursor on the directory and push Enter. Backspace goes back.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Go to `/tmp/tuifile-uat/src`. Put the cursor on `main.rs`. Push F9. | A window with the title "tuifile-view" opens in less than 1 second. It shows the code with colors and line numbers. The status bar of tuifile shows "Follow". The function key bar shows "9 Follow". | |
| 2 | Push Down and Up in tuifile. | The viewer shows each cursor entry immediately. tuifile keeps the keyboard focus. The viewer does not take the focus. | |
| 3 | Go to `/tmp/tuifile-uat/view`. Move the cursor to `gradient.bmp` and `shapes.svg`. | The viewer shows a gradient from blue-black to yellow, and a green rectangle and a red circle. The top bar shows the type and the size. | |
| 4 | Move the cursor to `binary.dat`, `latin1.txt` and `big.log`. | `binary.dat` shows in hex: offset, 16 bytes, ASCII. `latin1.txt` shows "café". `big.log` shows 100,000 lines and scrolls smoothly. | |
| 5 | Move the cursor to a directory, then to `..`. | A directory shows the number of entries and the total size. `..` gives an empty window. | |
| 6 | Go to `/tmp/tuifile-uat/archives`. Move the cursor to a zip file. Then push Enter and move the cursor to a text file in the archive. | The viewer lists the entries of the archive. A file in the archive shows as text. | |
| 7 | Push Alt+T and select a light theme. | The viewer changes its colors to the colors of the theme. | |
| 8 | Push F9 again. Move the cursor. | The status bar shows "Follow mode is off". The viewer does not change. | |
| 9 | Put the cursor on `big.log`. Push Shift+F3. | The viewer shows the file. With the rule `no_focus`, Sway can keep the focus on tuifile. Then click the viewer to give it the focus. | |
| 10 | In the viewer, push `/`, write `request 500`, push Enter. Then push `n`, `p`, `w`, `h`, End and Home. | The match shows in the accent color. `n` and `p` go to the next and previous match. `w` wraps lines. `h` shows hex. | |
| 11 | Open `gradient.bmp` with Shift+F3. Push `+`, `-` and `0`. | The image zooms in, zooms out and fits the window again. | |
| 12 | Push Esc in the viewer. Then push F9 in tuifile, and close the viewer window. | Esc closes the viewer. When the viewer closes in follow mode, tuifile shows "The viewer stopped. Follow mode is off". | |
| 13 | Mark two files. Push Ctrl+C. Go to the other panel and to an empty directory. Push Ctrl+V. | The status bar shows "Copied 2 entries to the clipboard". Ctrl+V opens the copy dialog with the directory of the active panel. Enter copies the files. | |
| 14 | Push Ctrl+X on a file. Push Ctrl+V in another directory. | The move dialog opens. Enter moves the file. | |
| 15 | Push Alt+C on a file. Paste in another program. | The other program gets the full path of the file. | |
| 16 | Copy a file in another file manager. Push Ctrl+V in tuifile. | The copy dialog opens with that file. | |
| 17 | Go to `/tmp/tuifile-uat/docs`. Put the cursor on `notes.txt`. Push Alt+O. | The menu "Open with" shows the associations, the system default with its desktop file, "Other command…" and "Edit associations…". | |
| 18 | Select "Other command…". Write `gedit` or another program. | The file opens in that program. | |
| 19 | Push Alt+O. Select "Edit associations…". Push Insert. Accept `*.txt`. Write `mousepad` or another program. | The new line shows in the accent color. The status bar shows "Saved the file associations". The config file has the line: `$XDG_CONFIG_HOME/tuifile/config.toml`, or `~/.config/tuifile/config.toml` when the variable is not set. Your comments in the file stay. | |
| 20 | Push Enter on `notes.txt`. Then change the line with `e` and remove it with `d`. | Enter opens the file with the new program. The changes show at once and go to the config file. | |
| 21 | Push F10 in tuifile while the viewer is open. | tuifile stops. The viewer stops too. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the viewer show each file immediately in follow mode? | |
| Layout | Are the bars of the viewer, the menu and the editor clear? | |
| Colors | Do the viewer colors agree with the theme of tuifile? | |
| Keys | Are F9, Shift+F3, Alt+O and the clipboard keys easy to use? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

| No. | Problem | Change | Commit | State |
|---|---|---|---|---|
| 1 | Test 2: the viewer took the keyboard focus. | Add the rule `no_focus` to the preparation and to `docs/PLAN.md`. | `docs: Make the steps of UAT 07 clear` | Complete |
| 2 | Test 3: "Go to `view`" was not clear. | Give the full path of each directory. | `docs: Make the steps of UAT 07 clear` | Complete |
| 3 | Test 3: the BMP image showed as hex. Each file larger than 8 KiB lost one byte. | Keep all bytes of the first read. | `45b9daa` | Complete |
| 4 | Tests 13, 14 and 16: the clipboard keys did nothing in window mode. egui changed them to clipboard events. | Convert the clipboard events to keys. | `6393c68` | Complete |
| 5 | Ctrl+V did nothing. egui sent a paste event only when the clipboard had text. | Disable the clipboard keys of egui. | `9fc5cea` | Complete |
| 6 | The top bar, the bottom bar and the search of the viewer did not look like the TUI. | Use the font, the bars and the dialog layout of the TUI. | `85105fa` | Complete |
| 7 | F3 on an image showed hex in the terminal viewer. | F3 on an image opens the viewer window when Wayland is available. | `b21364e` | Complete |
