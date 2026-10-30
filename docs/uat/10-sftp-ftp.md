# UAT 10: SFTP and FTP

| Subject | Value |
|---|---|
| Milestone | 10: SFTP, then FTP |
| Commit | `24e62a0` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands in a first terminal:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    mkdir -p /tmp/tuifile-uat-server
    cp -r /tmp/tuifile-uat/archives /tmp/tuifile-uat-server/
    cargo xtask demo-server /tmp/tuifile-uat-server

The demo server shows the URLs and the SHA256 fingerprint of the host
key. Keep it in operation during the UAT. The user is `test`. The
password is `test`. The server gives access to
`/tmp/tuifile-uat-server`.

Run this command in a second terminal:

    target/release/tuifile /tmp/tuifile-uat

If `~/.ssh/known_hosts` has an old entry for `[127.0.0.1]:2222`,
remove it first with `ssh-keygen -R "[127.0.0.1]:2222"`.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Push Ctrl+F. | The connection menu opens. The first entry is "Quick connect". The colors are the colors of the hotlist menu. | OK |
| 2 | Select "Quick connect". Write `sftp://test@127.0.0.1:2222/`. Push Enter. | The status bar shows "Connecting to 127.0.0.1". The TUI does not stop. The dialog "Unknown host" opens. It shows the same fingerprint as the demo server. | OK |
| 3 | Select Stop. | An error dialog tells that the host key is not accepted. The panel does not change. | OK |
| 4 | Do test 2 again. Select Accept. | The password dialog opens. It shows `*` for each character. | OK |
| 5 | Write a wrong password. Push Enter. | The password dialog opens again. | OK |
| 6 | Write `test`. Push Enter. | In less than one second, the panel shows `archives`. The title of the panel is `sftp://test@127.0.0.1:2222/`. | OK |
| 7 | Push Ctrl+Shift+F. Then do test 2 again. | The program does not ask for the host key. It asks only for the password. | OK |
| 8 | Open `archives`. Move the cursor on a text file. Push F3. | The terminal viewer shows the text. Esc closes it. | OK |
| 9 | Push Enter on an image or a text file. | The file opens in its program after a short download. | OK |
| 10 | Push Alt+Q. Move the cursor through the files. | The preview panel shows each file. The cursor does not stop. Push Alt+Q again. | OK |
| 11 | Push F5 to copy a file to the local panel. Push Enter. | The progress dialog shows. The file is in the local panel. It has the same size. | OK |
| 12 | Push Tab. Mark three local files with Insert. Push Tab. Push F7 and make the directory `up`. Open `up`. Push Tab. Push F5. Push Enter. | The three files are in `up` on the server. No `.tuifile-*.part` file shows. Check with `ls -la /tmp/tuifile-uat-server/archives/up`. | OK |
| 13 | Push F5 with the same three files again. | The conflict dialog shows the size and the time of both files. Select Skip all. No file changes. | OK |
| 14 | In `up`, push Shift+F6 on a file. Write a new name. | The panel shows the new name. | OK |
| 15 | Push F8 on a file in `up`. | The confirm dialog tells that a remote directory has no trash. Select Delete. The file goes away. | OK |
| 16 | Mark a file in the remote panel. Push F6 to the local panel. | The file is in the local panel. The file is not on the server. | OK |
| 17 | Push F4 on a remote file. | The status bar shows "Use F5 to download the file first". | OK |
| 18 | Push Ctrl+F. Push Insert. | The menu shows the new connection. `~/.config/tuifile/config.toml` has a section `[[connection]]`. | OK |
| 19 | Push Ctrl+Shift+F. | The panel goes back to its last local directory. | OK |
| 20 | Push Ctrl+F. Select the saved connection. | The panel opens the remote directory again. | OK |
| 21 | Push F10. Start tuifile again. | The program starts in local directories. It does not connect. | OK |
| 22 | Push Ctrl+F. Select "Quick connect". Write `ftp://test@127.0.0.1:2121/`. | The password dialog tells that FTP sends the password as clear text. Write `test`. The panel shows the server. | OK |
| 23 | Do tests 8, 11, 12 and 15 on the FTP panel. | The results are the same as on SFTP. | OK |
| 24 | Push F5 on the FTP panel and select the SFTP panel as the target. Open the SFTP connection in the other panel first. | The copy from FTP to SFTP works. | OK |
| 25 | Write `sftp://test@127.0.0.1:9/` in "Quick connect". | An error dialog shows in a few seconds. The TUI does not stop. | OK |
| 26 | Stop the demo server with Ctrl+C. Push Ctrl+R on a remote panel. | An error shows. The program does not stop. | OK |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? | OK |
| Layout | Are the panels, the bars and the dialogs clear? | OK |
| Colors | Is the theme easy to read? | OK |
| Keys | Do the keys operate as in Double Commander? | OK |

## Other notes

The user approved all tests. The look and feel is OK.

## Changes from this UAT

None. The user found no problems.
