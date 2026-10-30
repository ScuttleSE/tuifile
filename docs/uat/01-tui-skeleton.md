# UAT 01: The TUI skeleton

| Subject | Value |
|---|---|
| Milestone | 1: the TUI skeleton |
| Commit | `0f91d16` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Use a terminal with a minimum size of 120 columns and 30 lines. Use a
terminal that supports the kitty keyboard protocol, for example foot,
kitty or WezTerm. Do the test of Ctrl+H in that terminal.

The log file is `~/.local/state/tuifile/tuifile.log`.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Start the program. | The program shows two panels immediately. Both panels show `/tmp/tuifile-uat`. The left panel is the active panel. Its border has the accent color (green). | `474aab6` |
| 2 | Look at the panels. | Each panel has a header row: Name, Ext, Size, Date. "Name↑" has an arrow. The first row is `..`. Directories come first, in natural order. | `2ffd962` |
| 3 | Look at the two bottom lines. | The status bar shows the cursor entry and the totals of the panel. The function key bar shows `1 Help` to `10 Exit`. Only `Exit` has a bright label. | `bd1206b` |
| 4 | Push Down, Up, Page Down, Page Up, Home and End. | The cursor moves immediately. The cursor does not jump. The list scrolls without flicker. | `dbd500c` |
| 5 | Push Tab two times. | The active panel changes each time. The inactive panel has a dim border and a dim cursor. | `29f0ef8` |
| 6 | Open `natural` with Enter. | The order is `file1.txt`, `file2.txt`, `file02.txt`, `File3.txt`, `file10.txt`, `file100.txt`. | |
| 7 | Push Backspace. | The panel shows the parent directory. The cursor is on `natural`. | |
| 8 | Open `..` with Enter. | The panel shows `/tmp`. The cursor is on `tuifile-uat`. Open `tuifile-uat` again. | |
| 9 | Push Ctrl+H. Push Ctrl+H again. | Hidden entries show in the muted color. Then they disappear. The cursor stays on the same entry. | |
| 10 | Put the cursor on `link-to-file`. Then on `link-dangling`. | The name has the symlink color (cyan). The status bar shows `-> target`. | |
| 11 | Open `link-to-dir`. | The panel opens the directory. The size column of the link shows `<LNK>`. | |
| 12 | Open `src`. Look at `run.sh`. | The executable file has the OK color. | |
| 13 | Open `sizes`. Push Ctrl+F6. Push Ctrl+F6 again. | Sort by size, ascending, then descending. The header shows "Size↑", then "Size↓". | |
| 14 | Push Ctrl+F3, Ctrl+F4 and Ctrl+F5. | Sort by name, by extension and by time. The arrow moves to the correct column. | |
| 15 | Open `names`. | Unicode names and names with spaces show correctly. Long names are cut. The columns stay aligned. | |
| 16 | Open `many` (100,000 entries). | The first entries show in less than 0.1 seconds. The status bar shows "Loading…" for a short time. Then it shows the totals. | |
| 17 | In `many`, push End, then Ctrl+F6 and Ctrl+F3. | The keys respond immediately. The sort completes in less than 0.5 seconds. The cursor stays on the same entry. | |
| 18 | Open `noaccess-dir`. | The panel shows an error in the crit color (red). The program does not stop. | |
| 19 | Push Ctrl+R in a directory. | The panel reads the directory again. The list does not flicker. | |
| 20 | Make the terminal smaller and larger. | The layout changes immediately. The columns Date, Size and Ext disappear on a narrow panel. | |
| 21 | Push F10. Start the program again. Push Ctrl+Q. | The program stops. The terminal is the same as before the start. The cursor of the shell is visible. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? | |
| Layout | Are the panels and the bars clear? | |
| Colors | Is the theme easy to read? | |
| Keys | Do the keys operate as in Double Commander? | |

## Other notes

The user did the tests in Terminator. Results:

- Tests 1, 4 to 9, 11 to 13, 15 to 17 and 19: OK.
- Test 2: OK. The terminal shows a title bar. The user wants a
  standalone window, as in tuistatus.
- Test 3: OK. The labels in the function key bar are hard to read.
- Test 10: A dangling link must show in a red color.
- Test 14: Ctrl+F3 does not operate.
- Test 18: The panel must not open a directory without read
  permission. The status bar must show the error.
- Test 20: OK. With a terminal of minimum size, the layout is not correct.
- Test 21: OK. The program does not open the last directories again.

## Second round

Build the program again. Start it with `target/release/tuifile` from a
Wayland session. Include `contrib/sway.conf` in the sway config to
remove the border.

| No. | Do this | Expected result | Result |
|---|---|---|---|
| R1 | Start the program without a path. | The program shows its own window without a terminal. The panels show the directories of the last session. | OK |
| R2 | Look at the function key bar. | The bar has no background. The numbers are green. The labels are easy to read. | OK |
| R3 | Look at `link-dangling` and `loop-a`. | The names show in red. | OK |
| R4 | Open `noaccess-dir`. | The panel stays in the current directory. The status bar shows the error in red. The next key removes the message. | OK |
| R5 | Push Ctrl+F6, then Ctrl+F3. | The sort changes to size, then to name. | OK |
| R6 | Make the window as small as possible. Then make it large again. | A small window shows "Terminal too small". The layout comes back without errors. | OK |
| R7 | Close the window with the close button of the compositor. | The program stops. The next start opens the same directories. | OK |
| R8 | Run `target/release/tuifile --terminal` in a terminal. | The program operates in the terminal as in the first round. | OK |

## Changes from this UAT

| No. | Task | Commit |
|---|---|---|
| 1 | Use the phosphor colors of tuistatus in the function key bar. Do not use a background color. | |
| 2 | Show dangling links and link loops in the crit color. | |
| 3 | Do not open a directory that the program cannot read. Show the error in the status bar. | |
| 4 | Show a message when the terminal is too small. The program must not stop at any size. | |
| 5 | Open the last directories of the two panels again when the start has no path. | |
| 6 | Show the TUI in a Wayland window. Get the keys directly from the window. This fixes Ctrl+F3. | `82cbfda`, `9e294e1`, `3a9ce6b` |
| 7 | In an SSH session, use terminal mode. | `e75b187` |
