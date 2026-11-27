# UAT 19: Text selection and clipboard in dialogs

| Subject | Value |
|---|---|
| Milestone | None. A change after a request of the user. |
| Commit | `f244b52` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Do the tests in the window. Then do tests 1, 2, 8 and 9 again with
`--terminal`.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Put the cursor on a file. Push F2. Push Ctrl+A. | All the name has the accent color as background. | |
| 2 | Push Ctrl+C. Push Esc. Put the cursor on a different file. Push F2. Push Ctrl+A, then Ctrl+V. | The name of the first file replaces the name. Enter renames the file to this name. | |
| 3 | Push F2 on a file. Push Shift+Home, then Shift+Right two times. | The selection becomes smaller from the left. Each key changes the selection immediately. | |
| 4 | Push F2 on a file. Drag the mouse over a part of the name. | The selection follows the mouse. | |
| 5 | Push F2 on a file with a space in the name. Double-click a word. | Only this word is selected. | |
| 6 | Push F2 on a file. Click in the middle of the name. Type a letter. | The letter is at the click position. | |
| 7 | Push F2 on a file. Select a part of the name. Push Ctrl+X. | The part is removed. Ctrl+V puts it back. | |
| 8 | Push F7. Paste a text from a different program with Ctrl+V. In the terminal, use the paste key of the terminal. | The text is in the input line. | |
| 9 | Open the multi-rename dialog. Use Ctrl+A, Ctrl+C and Ctrl+V in "Search" and "Replace". | The keys operate as in the F2 dialog. The list of new names changes after a paste. | |
| 10 | Type `echo hello` in the command line. Push Shift+Home, then Shift+Insert. | The clipboard text replaces the selection. Ctrl+C still copies the files. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? | |
| Layout | Are the panels, the bars and the dialogs clear? | |
| Colors | Is the selection easy to see in each theme? | |
| Keys | Do the keys operate as in Double Commander? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

<The agent writes the changes and their commits here.>
