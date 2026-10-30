# UAT 09: search, multi-rename, compare and preview panel

| Subject | Value |
|---|---|
| Milestone | 9: search, multi-rename, compare, preview panel |
| Commit | `179008c` |
| Result | Open |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Ctrl+M needs a terminal with the kitty keyboard protocol, or window
mode. In other terminals Ctrl+M sends the same code as Enter. In such a
terminal, bind the action to another key. Add these lines to
`~/.config/tuifile/config.toml`, then start the program again:

    [keys]
    "Alt+M" = "multi_rename"

The demo directory has these new subdirectories:

- `compare/left` and `compare/right`: data for the directory compare.
- `rename/`: 8 `IMG_*` files, `1.txt`, `2.txt`, `3.txt` and
  `existing.txt`.
- `find/`: a tree with about 2000 files. Five files have the text
  `needle`: `docs/notes.txt`, `src/a/b/c/deep.txt`,
  `.hidden/secret.txt`, `upper/shout.txt` (in upper case, `NEEDLE`) and
  `big/large.log` (1.1 MiB, the word is at the end). The file
  `needle-name.md` has the word only in its name. The directory
  `bulk/` has 2000 files `report-DDNN.txt` in 20 directories.

In this UAT, "Go to X" means: open the directory `/tmp/tuifile-uat/X` in
the active panel. The tests are independent, but the order below is the
best order. Use a new start of the program when a test says so.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Go to `find`. Push Alt+F7. | A dialog opens with the fields Name (value `*`) and Text (empty) and the buttons. The cursor is in a field. Tab and Shift+Tab move through the fields and the buttons. Esc closes the dialog. | |
| 2 | Push Alt+F7. In Text, write `needle`. Push Enter. | The result window covers the panels. The top line shows the filter and, at the right, the number of results and the state (searching, then done). You see 5 results. The result `.hidden/secret.txt` is in the list. The result `big/large.log` is in the list. The search ends in less than 2 seconds. The keys respond while the search runs. | |
| 3 | Push Esc. Push Alt+F7. In Text, write `NEEDLE`. Push Enter. | One result only: `upper/shout.txt`. Text with an upper-case letter does not ignore the case. | |
| 4 | Push Esc. Push Alt+F7. Make Name `*.txt`. Make Text empty. Push Enter. Write `rep42` as the filter. | About 2000 results. The counts at the right show the filter results and the total. The best matches show first: `report-0042.txt` and the names with the same letters in order are at the top. The window does not lag for each key. Backspace widens the list again. | |
| 5 | Use Down, Up, Page Down, Page Up, Home and End in the list. | The selection moves. The selection is clearly visible. | |
| 6 | Select a result. Push F3. | The terminal viewer shows the file. Push Esc or F10 to close the viewer. The result window is still open. | |
| 7 | Select a result in a subdirectory. Push Enter. | The window closes. The active panel shows the directory of the result. The cursor is on the file. | |
| 8 | Push Alt+F7 and Enter with the default values. While the search runs, push Esc. | The search stops at once and the window closes. The program responds immediately. | |
| 9 | Push Ctrl+S in a directory. Write `rep`. | A line ` Filter: rep▏ ` shows at the left in the bottom border of the panel. The line uses the accent color. The panel shows only the matching entries. The entry `..` stays. The order does not change. | |
| 10 | Go to `find/bulk/dir-00`. Push Ctrl+S, write `07`, then Enter. | The filter line stays and uses the muted color. The panel shows only the matching entries. Push Ctrl+A or `*`: only the shown entries get a mark. Push Ctrl+S, then Esc: the filter goes away and all entries show. The marked entries that were hidden stay as they were. | |
| 11 | Set a filter, push Enter, then open a subdirectory or push Backspace. | The filter goes away in the new directory. | |
| 12 | Go to `rename`. Push `+`, write `IMG_*.*`, push Enter. The 7 image files get a mark. `IMG_README` has no mark. Push Ctrl+M. | The multi-rename dialog covers the panels. The fields are at the top (Name pattern `[N].[E]`, Search, Replace, Regex, Case, Counter). The list below shows each old name and its new name. Unchanged names use the muted color. The button Rename is disabled because no name changes. | |
| 13 | In the dialog, set the Name pattern to `[N]_[C].[E]` and the Counter digits to `3`. | The list updates for each key. `IMG_0001.JPG` becomes `IMG_0001_001.JPG`, `IMG_0002.jpg` becomes `IMG_0002_002.jpg` and so on. The button Rename is enabled. | |
| 14 | Set the Name pattern to `[N].[E]`. Set Search to `^IMG_0*(\d+)`. Set Replace to `photo$1`. Push Space on Regex to turn it on. Then set Case to lower with Space on Case. | With Regex on, `IMG_0001.JPG` becomes `photo1.jpg`. Case lower makes all names lower case. `IMG_README` is not marked, so it does not show. | |
| 15 | Set Name pattern to `x` (no counter). | All names become `x`. All rows show a problem in the Crit color (duplicate name). The button Rename is disabled. Enter does nothing. Write `[Z]` in the pattern: an error line in the Crit color shows under the fields. | |
| 16 | Set Name pattern to `[N].[E]`, clear Search and Replace, set Case to Keep. Set Name pattern to `[N2-4]_[D].[E]`. Push Esc. | The list shows names like `MG__2023-11-14.JPG`. Esc closes the dialog. Nothing is renamed. | |
| 17 | Push `-`, write `*`, push Enter to remove all marks. Mark `1.txt`, `2.txt` and `3.txt` with Insert. Push Ctrl+M. Set Name pattern to `[C].[E]`. Set the Counter start to `2`. | The list shows `1.txt` to `2.txt`, `2.txt` to `3.txt`, `3.txt` to `4.txt`. No problem shows, because the dialog renames the entries in a safe order. Push Enter (or the button Rename). The panel shows `2.txt`, `3.txt`, `4.txt`. The content of `2.txt` is `one`. The cursor is on the new name of the entry. The marks are gone. | |
| 18 | Mark only `4.txt`. Push Ctrl+M. Set Name pattern to `existing.[E]`. | The row shows a problem in the Crit color. The button Rename is disabled. No file is replaced. Push Esc. | |
| 19 | Go to `compare` in both panels: left panel `compare/left`, right panel `compare/right`. Push Shift+F2. | A dialog asks for the method: Time, Size, Content and Cancel. | |
| 20 | Push Time (key `t`). | The marks appear at once. Left: `dir-only-left`, `mixed`, `newer-left.txt`, `only-left.txt`. Right: `dir-only-right`, `mixed`, `newer-right.txt`, `only-right.txt`. No other entry has a mark. The status bar tells the number of marked entries in each panel. | |
| 21 | Push Shift+F2, then Size (key `s`). | The old marks go away. Left: `dir-only-left`, `different-size.txt`, `mixed`, `only-left.txt`. Right: `dir-only-right`, `different-size.txt`, `mixed`, `only-right.txt`. | |
| 22 | Push Shift+F2, then Content (key `o`). | A progress dialog can show for a short time. The marks are the same as for Size, plus `same-size-other-content.txt` in both panels. `same.txt`, `dir-both` and the newer files stay unmarked. | |
| 23 | Put `compare/left` in both panels. Push Shift+F2 and Time. | No marks. The status bar shows "The directories are equal". | |
| 24 | Push Alt+Q. Put the cursor on `docs/notes.txt` (go to `docs` in the active panel). | The inactive panel becomes the preview panel with the title "Preview". Four header lines show the name, the size, the time and the mode. The text shows below. Long lines do not wrap. The border uses the color of an inactive panel. | |
| 25 | Move the cursor to `media/pixel.png`, to `misc/size-5m.bin` and to a directory. | A binary file shows as hex. A directory shows its names, directories first. `..` shows no preview. The preview follows the cursor in less than 0.2 seconds. A quick move with the Down key does not show old data. | |
| 26 | Hold the Down key in `many` (100,000 files). | The cursor stays smooth. The preview does not slow the cursor. | |
| 27 | Move the mouse wheel over the preview. | The preview scrolls. A click in the preview does nothing. | |
| 28 | Push Tab. | The other panel becomes active. The preview moves to the other side and shows the cursor entry of the new active panel. The hidden panel keeps its directory. Push Alt+Q: the panel shows again at the same place. | |
| 29 | Push Alt+Q to show the preview. Quit with F10. Start the program again. | The preview panel shows at the start. Push Alt+Q to hide it before you finish. | |

## Known limits

These limits come from the handoffs 0035 to 0040. They are not errors
in this UAT. Tell the agent when a limit annoys you.

- The preview has no key to scroll. Only the wheel scrolls.
- The preview shows text or hex. It does not show an image, a PDF or
  Markdown.
- A text file with one line of up to 1 MiB can make the preview slow.
- The function key bar keeps its normal labels in the multi-rename
  dialog and in the result window. The bar has no label for Alt+Q,
  Ctrl+S, Ctrl+M and Shift+F2.
- A long filter text is cut at the right. The text cursor can be out
  of view.
- The status bar counts the marked entries that the quick filter hides.
  After a compare, the text counts only the entries that show.
- A directory change during a content compare cancels it. Start it
  again.
- A read error in a content compare shows only a count, not the error
  text.
- After a crash, an entry can keep a temporary name
  `.tuifile-<random>.rename`.
- The wheel and the clicks do not set the text cursor in a field of
  the multi-rename dialog.
- The find operates only on local directories.

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? Are the search, the filter, the multi-rename list and the preview smooth? | |
| Layout | Are the find dialog, the result window, the multi-rename dialog and the preview panel clear? | |
| Colors | Are the filter line, the Crit problems, the marks and the preview easy to read? | |
| Keys | Do the keys operate as in Double Commander? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

<The agent writes the changes and their commits here.>
