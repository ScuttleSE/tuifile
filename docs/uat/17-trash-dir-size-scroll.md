# UAT 17: The key trash, directory sizes and long names

| Subject | Value |
|---|---|
| Milestone | Requests of the user after UAT 16 |
| Commit | `6f73915` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

The demo directory has directories with long names.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Make a test file. Push F8. | The dialog "Trash" shows. Push Esc. | |
| 2 | Add `trash = false` to the config. Save it. Push F8 on the test file. | The dialog "Delete" shows with the red border. Push Delete. The file is removed and is not in the trash. | |
| 3 | Remove `trash = false` from the config. Push F8. | The dialog "Trash" shows again. | |
| 4 | Put the cursor on a directory with files. Push Space. | The directory gets the mark. The size column shows "…" and then the total size in place of `<DIR>`. | |
| 4a | Push Insert on a different directory. | The directory gets the mark. The size column continues to show `<DIR>`. | |
| 5 | Move the cursor back to the directory. | The status bar shows the size in bytes. | |
| 6 | Push Space on a large directory, for example `/usr`. | The panel continues to respond while the size is calculated. | |
| 7 | Move the pointer onto a directory with a long name. Do not move it. | After 0.5 seconds, the full name scrolls in its column. Then it starts again. | |
| 8 | Move the pointer to a short name or out of the panel. | The scroll stops. The long name shows the cut text again. | |
| 9 | Do tests 7 and 8 with `--terminal`. | The behavior is the same. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Is the speed of the scroll good? | |
| Layout | Does the size fit in the size column? | |
| Colors | Is the theme easy to read? | |
| Keys | Do the keys operate as in Double Commander? | |

## Other notes

## Changes from this UAT

- [x] 1. Only Space calculates the size of a directory. Insert only sets the mark.
