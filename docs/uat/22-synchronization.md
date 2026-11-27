# UAT 22: Synchronization of directories

| Subject | Value |
|---|---|
| Milestone | 17. Synchronization of directories |
| Commit | `d524bc9` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Open `sync-left` in the left panel. Open `sync-right` in the right
panel. Make the test data again before tests 9 and 13. Use the
commands above.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Push Ctrl+F2. | The sync dialog opens. The defaults are: Compare by Time, Direction Both, Delete off, Include subdirectories on, Filter `*`, Hidden entries on, Verify off. | |
| 2 | Open the menu Commands. | The choice "Synchronize directories" is after "Compare directories". | |
| 3 | In the dialog, push Tab, Space, Left and Right. Click the field "Compare by". | Tab moves the focus. Space and the arrows change a choice. A click changes the choice. | |
| 4 | Push Enter with the defaults. | The status bar shows "Reading directories" for a short time. The preview replaces the panels immediately. | |
| 5 | Look at the preview. | `newer-left.txt`, `left-only.txt`, `left-dir`, `sub/inner-left.txt`, `skip.tmp` and `.hidden-left` show `→`. `newer-right.txt`, `right-only.txt`, `sub/inner-right.txt`, `other.tmp` and `.hidden-right` show `←`. `clash` shows `!`. Equal rows do not show. `left-dir` has one row. | |
| 6 | Push 1. Then push 1 again. | The equal rows show, for example `same.txt` with `=`. The second push hides them again. | |
| 7 | Put the cursor on `clash`. Push Right. Then push Space. | The row shows `→`. Then the row shows the action "None". | |
| 8 | Push Insert on two rows. Push Left. | The two rows have a mark. The two rows show `←`. | |
| 9 | Push Esc. Make the test data again. Push Ctrl+F2 and Enter. Push F5. | A confirm dialog shows the number of copies, the number of deletes and the size. | |
| 10 | Push Enter in the confirm dialog. | The job runs. Then the preview reads the trees again. Only `clash` stays with `!`. | |
| 11 | Push Esc. Look at the panels. | The two directories have the same files. `clash` is a file on the left and a directory on the right. | |
| 12 | Push F7 in the right panel and make the directory `/tmp/tuifile-uat/jobs-copy`. Open it in the right panel. Open `jobs` in the left panel. Push Ctrl+F2. Set Direction to "Left to right". Push Enter, F5 and Enter. Push F12 during the job. | The job list shows the job with the name "Sync". Pause and stop operate. | |
| 13 | Make the test data again. Push Ctrl+F2. Set Direction to "Left to right" and Delete on. Set Filter to `*;!*.tmp`. Push Enter. | `right-only.txt` and `.hidden-right` show `×→`. `skip.tmp` and `other.tmp` do not show. | |
| 14 | Push F5 and Enter. | The confirm dialog has the color of a danger. After the job, `sync-right/other.tmp` is still there. | |
| 15 | Push Ctrl+F2. Set Compare by to Content and Direction to "Left to right". Push Enter. | `content-differs.txt` and `size-differs.txt` show `→`. `same.txt` is equal. | |
| 16 | Put the cursor on the left panel in the archive `archives/demo.zip`. Open the right panel on an empty directory. Push Ctrl+F2. | Only the direction from the archive is available. A sync to the archive is not possible. | |
| 17 | Open the two panels on the same directory. Push Ctrl+F2. | An error dialog shows. | |
| 18 | Do test 4 again in terminal mode with `--terminal`. | The dialog and the preview have the same layout and the same keys. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? | |
| Layout | Are the preview columns clear? Is the confirm dialog clear? | |
| Colors | Are the arrows easy to see in the theme? | |
| Keys | Are the keys of the preview easy to use? Is Ctrl+F2 a good key? | |

## Questions for the user

Write an answer to each question.

| No. | Question | Answer |
|---|---|---|
| Q1 | The sync does not keep a record of the last sync. With the direction Both, a file that you deleted on one side comes back. Is this correct, or do you want a record? | |
| Q2 | The filter uses `;` between patterns and `!` to remove files. Is this syntax correct? | |
| Q3 | The preview hides the equal rows at the start. Is this correct? | |

## Known problems

- During the job, the progress dialog covers the preview. After the
  job, the cursor and the marks go back to the start.
- The size in the confirm dialog counts only files. A copy of a full
  directory adds its content during the job.
- A stop of the content compare stops the full sync.

## Other notes

<The user writes other notes here.>

## Changes from this UAT

The user approved the UAT without changes. The user accepted the
current behavior for the questions Q1 to Q3.

