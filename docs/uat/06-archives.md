# UAT 06: archives

| Subject | Value |
|---|---|
| Milestone | 6: archives in the VFS |
| Commit | `1772710` |
| Result | Open |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

The directory `archives/` has the test archives. The tests for cpio and
iso need `bsdtar` or `7z`. The test for tar.zst needs `zstd`.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Go to `archives/`. Put the cursor on `demo.zip`. Push Enter. | The panel shows the archive immediately. The title is `/tmp/tuifile-uat/archives/demo.zip`. The list has `..` and `content`. | |
| 2 | Open `content`. Look at the columns. | The panel shows `readme.txt`, `sub`, `tool.sh` and `link-to-readme`. The sizes and the dates are correct. `tool.sh` has the executable color. The link has the link color. The title ends with `demo.zip/content`. | |
| 3 | Push Backspace two times. | The first push goes to the root of the archive. The second push goes to `archives/`. The cursor is on `demo.zip`. | |
| 4 | Open each archive: `demo.tar`, `demo.tar.gz`, `demo.tar.bz2`, `demo.tar.xz`, `demo.tar.zst`, `demo.7z`, `demo.cpio`, `demo.iso`. | Each archive shows the same tree. `demo.7z` has no `link-to-readme`. | |
| 5 | Open `single.txt.gz`. | The panel shows one file `single.txt`. | |
| 6 | Open `nested.zip`. Then open `demo.tar.gz` in it. | The archive in the archive opens. The title shows both archive names. | |
| 7 | Push Enter on `broken.zip`. | The panel stays in `archives/`. The status bar shows an error. The program does not stop. | |
| 8 | In `demo.zip/content`, put the cursor on `readme.txt`. Push F3. | The terminal viewer shows "Text in an archive.". Esc closes it. | |
| 9 | Push Enter on `readme.txt`. | The status bar shows "Extracting…". Then the default program of the system opens the file. | |
| 10 | In the archive, push F7, F8, Shift+F6, F6 and F4. | Each key shows the error "An archive is read-only. Use F5 to copy from it". No dialog opens. | |
| 11 | Make the other panel show `/tmp/tuifile-uat/ops/conflict/dst`. In the archive, mark `readme.txt` and `sub`. Push F5. Push Enter. | The dialog "Extract" shows the path of the other panel. After Enter, the other panel shows `readme.txt` and `sub`. `sub/size-1m.bin` has 1,048,576 bytes. | |
| 12 | Push F5 again with the same marks. Push Enter. | The conflict dialog opens. "Skip" keeps the old files. "Overwrite" replaces them. No `.tuifile-` entry stays in the directory. Push Ctrl+H to see hidden entries. | |
| 13 | Go to `/tmp/tuifile-uat/docs`. Mark the two files. Push Alt+F5. | The dialog "Pack" shows a path in the other panel with the extension `.zip`. The text gives the formats. | |
| 14 | Change the extension to `.tar.xz`. Push Enter. | The other panel shows the new archive. Enter on it shows the two files. | |
| 15 | Push Alt+F5 again with the same path. Push Enter. | The conflict dialog opens. "Skip" keeps the archive. | |
| 16 | Push Alt+F5. Type the extension `.abc`. Push Enter. | The status bar shows "Unknown archive format". | |
| 17 | Open `demo.zip`. Quit with F10. Start the program again. | The panel shows `archives/`, the directory of the archive. | |
| 18 | Open `/tmp/tuifile-uat/many` in the other panel. Pack it with Alt+F5 to `many.tar.gz`. | The progress dialog shows the progress. F12 and "Background" operate as for a copy. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Do the archives open immediately? Is the scroll smooth in an archive? | |
| Layout | Is the title of the panel clear in an archive? Are the dialogs "Extract" and "Pack" clear? | |
| Colors | Do the entries in an archive have the same colors as local entries? | |
| Keys | Do Enter, Backspace, F5 and Alt+F5 operate as in Double Commander? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

<The agent writes the changes and their commits here.>
