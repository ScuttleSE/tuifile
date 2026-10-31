# UAT 11: known bugs and CVEs

| Subject | Value |
|---|---|
| Milestone | 11: known bugs and CVEs |
| Commit | `2ca099a` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

If `/tmp/tuifile-uat` exists, add `--force` to `demo-dir`.

Use a Wayland session. `docs/audit.md` gives the rows A1 to A23.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Open the directory `audit`. Look at the names. | The colors of the terminal do not change. Each control character shows as `·`. The name `esc-·[31mred·[0m.txt` shows in the normal color. No name goes to a second line. (A1) | |
| 2 | Move the cursor to `bidi-·txt.exe`. Look at the name and the status bar. | The name ends with `txt.exe`. The order of the characters does not change. (A1) | |
| 3 | Move the cursor to `newline-a·b.txt`. Push F8. | The dialog shows the name on one line with `·`. Push Esc. The file stays. (A1) | |
| 4 | Move the cursor to `-rf.txt`. Push Enter. | The default program opens the file. No other file changes. (A2) | |
| 5 | Move the cursor to `$(touch pwned).txt`. Push Enter. Then push Ctrl+R. | The default program opens the file. No file `pwned` shows in the directory. (A2) | |
| 6 | Move the cursor to `garbage.png`. Push F3. Do the same for `garbage.pdf`, `garbage.mp3`, `garbage.ttf` and `deep.json`. | The viewer opens each file in less than 2 seconds. It shows hex or a message. The viewer does not stop and does not stay on "Loading". (A23) | |
| 7 | Push Enter on `slip.tar`. Then push Enter on `slip.zip`. | Each archive opens. Only `ok.txt` and names inside the archive show. No entry is `..`. (A5) | |
| 8 | Open `slip.tar`. Mark all entries. Push F5 and copy to `/tmp/tuifile-uat/out`. | The copy completes or shows an error. No file `evil.txt` shows in `/tmp/tuifile-uat` or `/tmp`. (A5) | |
| 9 | Open `linkwrite.tar`. Push F5 and copy all to `/tmp/tuifile-uat/out2`. | No file `/tmp/evil.txt` exists after the copy. (A5) | |
| 10 | Push Enter on `truncated.zip`. Then push F3 on `bomb.gz`. | `truncated.zip` shows an error in the status bar. The viewer shows the start of `bomb.gz`. The program does not stop or freeze. (A6) | |
| 11 | Open `hardlink`. Put the cursor on `a.txt`. Push F5. Write the target `/tmp/tuifile-uat/audit/hardlink/b.txt`. Select overwrite. | The program shows an error: the same file. `a.txt` keeps its text. (A9) | |
| 12 | Open `case`. Push Shift+F6 on `readme.txt`. Write `README.txt`. Push Enter. | The name changes to `README.txt`. The text stays. No temporary file shows. (A14) | |
| 13 | Make a directory `d` with F7. Push F5 on `d`. Write the target `d/sub`. | The program shows an error: a directory into itself. (A8) | |
| 14 | Push Shift+F6 on a file. Write the name of a different file in the same directory. Push Enter. | The program asks or shows an error. It does not replace the other file without a question. (A14) | |
| 15 | Stop tuifile. Run `WAYLAND_DISPLAY=$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY env -u XDG_RUNTIME_DIR target/release/tuifile /tmp/tuifile-uat`. Push F3 on a text file. Then run `ls -ld ${TMPDIR:-/tmp}/tuifile-$(id -u)`. Then run `env -u XDG_RUNTIME_DIR target/release/tuifile /tmp/tuifile-uat`. | The first command opens the window and the viewer. The directory has the mode `drwx------`. The last command runs tuifile in the terminal. It does not show a winit error. (A4) | First run: winit error. Change 2. |
| 16 | Run `ls -l ~/.local/state/tuifile` and `ls -ld ~/.local/state/tuifile`. Use the directory of the state file and the log file on your system. | The files have the mode `-rw-------`. The directory has the mode `drwx------`. (A21) | First run: directory `drwxr-xr-x`. Change 1. |
| 17 | Stop tuifile. Run `env -u WAYLAND_DISPLAY -u DISPLAY target/release/tuifile /tmp/tuifile-uat`. Push F3 on a text file. Then push Ctrl+C on a file. | The status bar tells that the viewer did not start. It tells that the clipboard is not available. The program does not stop. (A20) | First run: the viewer opened through XWayland. The test did not remove `DISPLAY`. Change 3. |
| 18 | Run `cargo xtask demo-server /tmp/tuifile-uat`. Push Ctrl+F and connect to the SFTP server. Then change the host key of the server in `known_hosts` and connect again. | The first connection asks for the host key. The second connection shows an error about a changed key. It does not give an "Accept" button. (A16) | |
| 19 | Open the same SFTP server in both panels. Push F6 on a file and move it to the same directory in the other panel. | The program shows an error: the same file. The file stays on the server. (A18) | |
| 20 | Stop tuifile with an open SFTP connection. | The program stops in less than 1 second. (A18) | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? | |
| Layout | Are the panels, the bars and the dialogs clear? | |
| Colors | Is the theme easy to read? | |
| Keys | Do the keys operate as in Double Commander? | |
| Names | Is the character `·` for a control character clear? | |

## Other notes

The user wrote OK for all other tests and for the look and feel.

## Changes from this UAT

| No. | Problem | Change | Commit | State |
|---|---|---|---|---|
| 1 | Test 16: the old state directory had the mode 0755. | The program sets mode 0700 on an old state directory and mode 0600 on an old log file. | `b06b534` | Done |
| 2 | Test 15: without `XDG_RUNTIME_DIR`, the start stopped with a winit error. | The automatic mode finds the Wayland socket. Without the socket, tuifile runs in the terminal. Test 15 gives an absolute `WAYLAND_DISPLAY`. | `f6b3105` | Done |
| 3 | Test 17: the viewer opened through XWayland. | Test 17 also removes `DISPLAY`. The behavior is correct. | This commit | Done |

The user did the tests 15, 16 and 17 again. All tests are OK. The user approved the UAT.
