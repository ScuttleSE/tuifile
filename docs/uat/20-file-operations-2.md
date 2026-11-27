# UAT 20: File operations, part 2

| Subject | Value |
|---|---|
| Milestone | 15. File operations |
| Commit | `d7f356b` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    head -c 300M /dev/urandom > /tmp/tuifile-uat/big.bin
    printf 'abc' > /tmp/tuifile-uat/wipe-me.txt
    target/release/tuifile /tmp/tuifile-uat

Use a directory on ext4 or tmpfs for tests 12 to 15. On btrfs, the
wipe job shows the copy-on-write error.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Look at the size of `big.bin` in the panel. | The panel shows `300M`. | |
| 2 | Set `size_base = 1000` in `~/.config/tuifile/config.toml`. Do not stop tuifile. | The panel shows `315M` for `big.bin`. The status bar and the dialogs use the same units. | |
| 3 | Set `size_base = 5`. | The config error dialog shows the key `size_base`. Remove the key after the test. | |
| 4 | Put the cursor on a file. Push F5. | The dialog shows the target directory and the field "Target pattern" with `*.*`. Three check boxes for owner, permissions and times are marked. The check box for links is empty. | |
| 5 | Push Tab until a check box has the accent color. Push Space. | The check box changes. A mouse click also changes it. | |
| 6 | Set the target directory to the same directory. Set the pattern to `*.bak`. Push Enter. | A copy with the extension `.bak` is in the panel. The source is not changed. | |
| 7 | Push F5. Clear the pattern. Push Enter. | The status bar shows a red message. No job starts. | |
| 8 | Push F6 on a file. | The dialog has no check box for links. The move operates as before. | |
| 9 | Open the menu, then File, then "Split file…". Put the cursor on `big.bin` first. | The dialog shows the name, the size, the checksum file name, the target directory and the part size `100M`. | |
| 10 | Push Enter. | The progress dialog has the title "Split". Then `big.bin.001` to `big.bin.003` and `big.bin.blake3` are in the target panel. | |
| 11 | Delete `big.bin`. Put the cursor on `big.bin.001`. Open File, then "Combine files…". Push Enter. | The progress dialog has the title "Combine". Then `big.bin` is in the target panel. The status bar shows "Combine: complete". | |
| 12 | Change one byte in `big.bin.002`. Combine the parts again into a different directory. | An error dialog tells that the checksum is wrong. No file `big.bin` is in that directory. | |
| 13 | Put the cursor on `wipe-me.txt`. Open File, then "Wipe (secure delete)…". | The dialog has a red frame, the warning about SSDs and copy-on-write file systems, and the field "Number of passes" with `3`. | |
| 14 | Push Enter in the field. | The dialog closes. The file stays. Enter selects Cancel. | |
| 15 | Open the wipe dialog again. Push Tab to "Delete". Push Enter. | The progress dialog shows "Secure delete". The file is removed. | |
| 16 | Wipe a copy of `big.bin` with 3 passes. Push Stop during the job. | The job stops in less than one second. The file stays. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? | |
| Layout | Are the F5 dialog, the split dialog and the wipe dialog clear? | |
| Colors | Is the theme easy to read? Is the wipe dialog clearly dangerous? | |
| Keys | Do the keys operate as in Double Commander? Is Cancel as the default in the wipe dialog correct? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

The user approved the UAT. No changes are necessary.

