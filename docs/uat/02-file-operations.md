# UAT 02: Marks and file operations

| Subject | Value |
|---|---|
| Milestone | 2: marks and file operations |
| Commit | `b55cb2c` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat --force
    target/release/tuifile /tmp/tuifile-uat

The directory `ops/` has the test data of this UAT. The file
`ops/big.bin` is 1 GiB. Use `--big 256` for a smaller file.

On btrfs and XFS, a copy in one file system uses a reflink. Then the
copy of `big.bin` is immediate and the progress dialog does not show.
For test 9, use "OK and check", or copy to a different file system,
for example from `/tmp` to your home directory.

The log file is `~/.local/state/tuifile/tuifile.log`.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Open `ops/patterns`. Push Insert three times. | Each push sets the mark and moves the cursor down. Marked entries are bold and have the marked color (amber). The row `..` gets no mark. || OK |
| 2 | Look at the status bar. Push Space on a marked entry. | The right side shows "Marked: N dirs, N files, size" in amber. Space removes the mark and moves the cursor down. || OK |
| 3 | Push `*`. Then push Ctrl+A. | `*` inverts the marks. Ctrl+A marks all entries. || OK |
| 4 | Push `-` and Enter. Push `+`. Write `*.jpg;*.MD` and push Enter. | The first dialog removes the marks of all files. Then `photo.JPG` and `notes.md` are marked. The directory `dir.txt` has no mark. The status bar shows "Marked 2 files". || OK |
| 5 | Look at the dialog of test 4 again. | The dialog has a border in the accent color, a title, a line of text, an input line and the buttons `[ OK ]` and `[ Cancel ]`. The selected button has a green background. || OK |
| 6 | In the left panel, open `ops/conflict/src`. In the right panel, open `ops/conflict/dst`. In the left panel, push Ctrl+A, then F5. | A dialog "Copy" shows "Copy 3 entries to:" and the path of the right panel. The buttons are OK, "OK and check" and Cancel. || OK |
| 7 | Push Enter. | A dialog "Copy: the target exists" shows the target `a.txt` and the source, each with its size and time. The border is amber. The first letters of the buttons are underlined. || No underline. Fixed in `d5aa6aa`. |
| 8 | Push `s` (Skip). At `b.txt`, push `o` (Overwrite). | `a.txt` in the right panel still has 4 bytes. `b.txt` and `c.txt` have the new content. The status bar shows "Copy: 1 skipped". The marks in the left panel stay. || OK. The hotkeys work. |
| 9 | Go to `ops`. Put the cursor on `big.bin`. Push F5, then select "OK and check" with Tab and push Enter. Use a target directory that does not have the file yet. | After 0.2 seconds, the progress dialog shows: the file name, a bar, the percent, the files, the bytes and the speed. The bar moves smoothly. || OK. A file of 4 GiB on a disk is necessary. |
| 10 | During the copy of test 9, push Esc. | The dialog disappears. The copy continues. The status bar shows "Copy NN%". You can move the cursor and change the directory. || OK. No key to show the dialog again. Fixed in `ef5451a`. |
| 11 | Copy `big.bin` again to a different directory. In the progress dialog, push `t` (Stop). | The job stops. The status bar shows "Copy: stopped". The target directory has no `big.bin` and no `.tuifile-*.part` file. Push Ctrl+H to see hidden files. || OK |
| 12 | Open `ops`. Put the cursor on `tree`. Push F6. Write a path on a different file system, for example `~/tuifile-test`. Make the directory first with F7 if necessary. | The move copies 3000 files with a progress dialog. Then `ops/tree` is gone. The target has all 3000 files. || OK |
| 13 | Open `ops/errors`. Push Ctrl+A, then F5 to the other panel. | An error dialog with a red border shows "Cannot read …/unreadable.txt: Permission denied". The buttons are Retry, Skip, "Skip all" and Stop. || OK |
| 14 | Push `r` (Retry), then `s` (Skip). | Retry shows the same error again. After Skip, the job copies the two good files. || OK |
| 15 | Push F7. Write `new dir` and push Enter. Push F7 again. Write `a/b` and push Enter. | The panel shows `new dir`. The cursor is on it. The second name gives a red message "The name must not contain "/"". || OK |
| 16 | Put the cursor on `good1.txt`. Push Shift+F6 or F2. | The input line has `good1.txt`. The text cursor is before `.txt`. Write `-x` and push Enter. The file is now `good1-x.txt`. || OK |
| 17 | Put the cursor on `good1-x.txt`. Push F8, then Enter. | A dialog with an amber border asks to move the entry to the trash. After Enter, the file is gone from the panel. The file manager of the desktop shows it in the trash and can restore it. || OK |
| 18 | Put the cursor on `new dir`. Push Shift+F8. Push Enter. | The dialog has a red border and the text "You cannot restore the entries". "Cancel" is selected. Enter closes the dialog. The directory stays. || OK |
| 19 | Push Shift+F8 again. Push `d`. | The directory is gone. || OK |
| 20 | In a shell, run `touch /tmp/tuifile-uat/ops/patterns/from-shell.txt`. | The panel shows the new file in less than 1 second. The cursor stays on the same entry. || OK |
| 21 | Start a copy of `big.bin` again. Push Esc. Push F10. | A dialog "Quit" asks to stop the job. Cancel keeps the program open. OK stops the job. Then the program stops. No `.tuifile-*.part` file stays. || OK |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately during a copy? || OK |
| Layout | Are the dialogs clear? Do all dialogs have the same layout? || OK |
| Colors | Are the marked entries and the dialog borders easy to see? || OK |
| Keys | Do the keys operate as in Double Commander? Is Esc in the progress dialog correct? || OK |

## Other notes

The user accepts these decisions:

- Esc in the progress dialog hides the dialog. It does not stop the
  job. Double Commander stops the job.
- The default button of Shift+F8 is "Cancel".
- Space marks the entry. It does not calculate the size of a
  directory yet.

The user asks for mouse control, as in Midnight Commander and Double
Commander. `docs/PLAN.md` records the request.

## Changes from this UAT

1. Test 7: Window mode does not show the line under the hotkey
   letters. Fix: paint the underline in window mode.
2. Tests 9 to 12: The user cannot show the progress dialog again after
   Esc or "Background". Fix: add a key that shows the progress dialog.

Do these tests again after the fixes:

| No. | Do this | Expected result | Result |
|---|---|---|---|
| R1 | Do test 7 again in window mode. | The first letter of each button has a line under it, for example the O of Overwrite. || OK |
| R2 | Start a copy of `big.bin`. Push Esc. | The status bar shows "Copy NN% · F12 shows". || OK |
| R3 | Push F12. | The progress dialog shows again. The copy continues. || OK |
| R4 | Push F12 when no job runs. | The status bar shows "No job runs". || OK |
