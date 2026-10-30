# UAT 03: Mouse, terminal viewer, editor and command line

| Subject | Value |
|---|---|
| Milestone | 3: mouse, terminal viewer, editor and command line |
| Commit | `380fe38` |
| Result | Changes necessary |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat --force --big 16
    target/release/tuifile /tmp/tuifile-uat

The command opens window mode. Some tests use terminal mode. For these
tests, run this command in a terminal:

    target/release/tuifile --terminal /tmp/tuifile-uat

Set the variable `EDITOR`, for example `export EDITOR=vim`. For test
15, window mode needs a terminal emulator. The variable `TERMINAL`
selects it, for example `export TERMINAL=foot`.

The directory `view/` has the test data of the terminal viewer. The
log file is `~/.local/state/tuifile/tuifile.log`.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Click an entry in the inactive panel. | The panel becomes the active panel. Its border has the accent color. The cursor moves to the entry. | OK |
| 2 | Double click the directory `docs`. Then double click the row `..`. | The first double click opens `docs`. The second double click opens the parent directory. The cursor is on `docs`. | OK |
| 3 | Right click three files. Right click one of them again. | Each right click sets or removes the mark. The cursor does not move. The status bar shows the marked entries. | OK. The user asks for a drag with the right button to mark many entries. |
| 4 | Open `many`. Turn the mouse wheel down and up. | Each step scrolls three rows. The scroll is smooth. The cursor stays on the screen. | OK |
| 5 | Click the column header "Size". Click it again. | The first click sorts by size, with `Size↑`. The second click changes the direction to `Size↓`. | OK |
| 6 | Click "7MkDir" in the function key bar. Click `[ Cancel ]`. | The first click opens the dialog "Make directory". The click on the button closes it. | OK |
| 7 | In terminal mode, do tests 1, 3, 4 and 5 again. | The mouse operates as in window mode. | OK |
| 8 | Open `view`. Put the cursor on `big.log`. Push F3. | The terminal viewer opens immediately. The first line shows the path, "Text, wrap", the size and the percent. The last line shows `2Unwrap 3Quit 4Hex 7Search 10Quit`. | OK |
| 9 | Push Page Down, End and Home. Hold the Down key. | The text scrolls without a delay. End shows the last line at the bottom of the screen and 100%. | OK |
| 10 | Push F7. Write `request 5000 ` and push Enter. Push `n`. Push F7 and search `nothing-here`. | The line of the match is at the top. The match has a different background color. `n` finds the next match. The last search shows "Not found: nothing-here" in amber. | OK |
| 11 | Close the viewer with Esc. Open `long-lines.txt` with F3. Push F2. Push Right and Left. | Long lines wrap first. After F2, the lines do not wrap. Right and Left scroll the text by 8 columns. | OK |
| 12 | Open `tabs-and-utf8.txt` and `latin1.txt`. | The tabs align at 8 columns. The Unicode text is correct. The control characters show as `·`. `latin1.txt` shows `caf�`. | OK |
| 13 | Put the cursor on `binary.dat`. Push F3. Then push F4. | The file opens as hex: an offset, 16 bytes with a gap after 8 bytes, and the characters. F4 changes to text. | OK. The text of the test did not tell to push F3. |
| 14 | In the viewer, turn the mouse wheel. Click "10Quit". Push F3 on a directory. | The wheel scrolls three rows. The click closes the viewer. F3 on a directory opens the directory. | OK |
| 15 | In window mode, put the cursor on `docs/notes.txt`. Push F4. Change the file and save it. Close the editor. | A terminal emulator opens with the editor and the file. The TUI continues. After the editor stops, the panel shows the new size. | With `EDITOR=code`, the TUI flashed. |
| 16 | In terminal mode, push F4 on `docs/notes.txt`. Quit the editor. | The editor uses the terminal. After the editor stops, the TUI shows again. The mouse still operates. | OK |
| 17 | In window mode, write `ls -la` and push Enter. | The command line above the function key bar shows the text. After Enter, the terminal viewer shows the output. The title is "$ ls -la (exit code 0)". Esc closes it. | OK |
| 18 | With an empty command line, push Space. Then write `x`, push Space and write `y`. Push Esc. | The first Space marks the cursor entry. After `x`, Space writes a space in the command line. Esc clears the command line. | OK |
| 19 | Write `cd ~` and push Enter. Then write `cd /tmp/tuifile-uat/docs` and push Enter. | The active panel opens the home directory, then `docs`. The prompt of the command line shows the directory. | OK |
| 20 | Write `touch new.txt` and push Enter. Write `false` and push Enter. | The panel shows `new.txt`. The status bar shows "touch new.txt: exit code 0". The second command shows "false: exit code 1" in amber. | OK |
| 21 | In terminal mode, write `ls` and push Enter. Push Enter again. | The terminal shows the command, the output and "[exit code 0] Push Enter to go back to tuifile." The second Enter shows the TUI again. | OK |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Do the mouse and the viewer respond immediately? | OK |
| Layout | Are the viewer and the command line clear? | OK |
| Colors | Is the match in the viewer easy to see? | OK |
| Keys | Do the keys of the viewer and of the command line operate as you expect? | OK |

## Other notes

These decisions need your approval:

- In window mode, the command line cannot run interactive commands.
  The output shows in the terminal viewer after the command stops.
- In window mode, F4 always starts a terminal emulator.
- The terminal viewer reads a maximum of 16 MiB of a file.
- When the command line is empty, Space, `+`, `-` and `*` mark entries.

## Changes from this UAT

- [x] Test 3: mark many entries with a drag of the right button.
  Fixed in `bf03651`.
- [x] Test 13: the test did not tell the user to push F3. The text is
  now correct.
- [x] Test 15: a graphical editor got the terminal or a terminal
  emulator, and the TUI flashed. Known graphical editors, for example
  `code`, now start directly. Fixed in `ea16883`.
- [x] Test 15a: VS Code opened a new window. The program now adds the
  option `-r` for the VS Code family. Fixed in `d6e8855`.

Do these tests again:

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 3a | Hold the right button on an entry without a mark. Move the mouse down over five entries. Release. Do it again from a marked entry. | The first drag marks all six entries. The second drag removes the marks. The cursor does not move. | |
| 15a | Set `EDITOR=code`. In window mode and in terminal mode, push F4 on `docs/notes.txt`. | VS Code opens the file in the last window. The TUI does not flash. | OK |
