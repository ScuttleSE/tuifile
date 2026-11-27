# UAT 18: Refresh of a directory in one step

| Subject | Value |
|---|---|
| Milestone | Request of the user: a refresh must not sort the list while you look |
| Commit | `870053e` |
| Result | Open |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Open a second terminal. Use it to change the directory `many`. This
directory has 100,000 files.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Open the directory `many`. Put the cursor on a file in the middle of the list. In the second terminal, run `touch /tmp/tuifile-uat/many/aaa-new`. | Within approximately 1 second, the list changes one time. The list does not show a partial list or change its order more than one time. The cursor stays on the same file. | |
| 2 | Mark three files with Insert. In the second terminal, run `for i in $(seq 1 50); do touch /tmp/tuifile-uat/many/x$i; sleep 0.1; done`. | The list changes approximately one time each second. Each change shows the full sorted list. The marks and the cursor stay on the same files. | |
| 3 | In the second terminal, remove the file under the cursor with `rm`. | The list changes one time. The cursor goes to the file on the same row. | |
| 4 | Type a quick filter with Ctrl+S, for example `x1`. In the second terminal, run `touch /tmp/tuifile-uat/many/x1000`. | The filter stays. The new file shows in the filtered list after one change. | |
| 5 | Press Ctrl+R. | The list changes one time. The cursor and the marks stay. | |
| 6 | Run `mkdir /tmp/tuifile-uat/gone` in the second terminal. Open `gone` in tuifile. Then run `rmdir /tmp/tuifile-uat/gone`. | The panel shows an error for the removed directory. The program does not stop. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does a refresh come quickly enough? | |
| Layout | Does the list stay calm during a refresh? | |
| Colors | No change. | |
| Keys | Does Ctrl+R operate as before? | |

## Other notes

The user moved this UAT to the time after milestone 20.

## Changes from this UAT

<The agent writes the changes and their commits here.>
