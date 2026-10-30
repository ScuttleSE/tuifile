# UAT 05: tabs, hotlist, history, swap and file associations

| Subject | Value |
|---|---|
| Milestone | 5: tabs, the hotlist, the history and the swap of the panels |
| Commit | `92a7efd` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat

These tests use a separate config directory and a separate state
directory. Your own files do not change. Make the config with these
commands:

    mkdir -p /tmp/tuifile-uat-config/tuifile
    printf '[open]\n"*.md" = "less"\n"[" = "bad"\n' \
      > /tmp/tuifile-uat-config/tuifile/config.toml
    export XDG_CONFIG_HOME=/tmp/tuifile-uat-config
    export XDG_STATE_HOME=/tmp/tuifile-uat-state

Do the tests in window mode first. Then do tests 3, 4, 9 and 14 again
with `--terminal`. Many terminals do not send Ctrl+Tab. In a terminal,
use Ctrl+Page Down and Ctrl+Page Up.

Start the program with this command:

    target/release/tuifile /tmp/tuifile-uat

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Start the program. | The dialog "Config errors" shows one error for the pattern `[`. Push Enter to close it. | |
| 2 | Push Ctrl+T. | The left panel has a second tab. The bottom border of the panel shows `1:tuifile-uat` and `2:tuifile-uat`. Tab 2 has reverse colors. | |
| 3 | Go to `docs`. Push Ctrl+Tab, then Ctrl+Shift+Tab. | Each push changes the tab immediately. Tab 1 shows `/tmp/tuifile-uat`. Tab 2 shows `docs`. The labels change. | |
| 4 | Push Ctrl+W. Then push Ctrl+W again. | The first push closes the active tab. The tab bar goes away. The second push shows "The panel has only one tab" in the status bar. | |
| 5 | Push Tab to go to the right panel. Go to `media`. Push Ctrl+U. | The two panels change sides. The right panel stays the active panel. It now shows the old left directory. | |
| 6 | Put the cursor on `deep`. Push Ctrl+Left. | The left panel shows `/tmp/tuifile-uat/deep`. The right panel stays active. | |
| 7 | In the right panel, go to `deep`, then `l1`, then `l2`. Push Alt+Left two times. | The panel goes back to `l1`, then to `deep`. The cursor is on the directory that you came from. | |
| 8 | Push Alt+Right. Then push Alt+Down. | Alt+Right goes forward to `l1`. The menu "History" opens. The newest directory is at the top. The marker `▸` is on `l1`. | |
| 9 | Select the top directory with Up. Push Enter. | The menu closes. The panel shows that directory. | |
| 10 | Push Ctrl+D. | The menu "Hotlist" opens. It tells that the hotlist is empty. | |
| 11 | Push Insert. Push Esc. Go to `/tmp/tuifile-uat/docs`. Push Ctrl+D, then Insert. | The hotlist shows two directories. The marker is on the new directory. | |
| 12 | Select the first directory. Push Enter. | The panel goes to the first directory of the hotlist. | |
| 13 | Push Ctrl+D. Push Delete. Push Esc. Push F10. Start the program again. Push Ctrl+D. | The hotlist has only one directory. The tabs of the panels are the same as before F10. | |
| 14 | Go to `media`. Put the cursor on `pixel.png`. Push Enter. | The default image viewer of the system shows the image. tuifile continues to operate. | |
| 15 | Go to `docs`. Put the cursor on `readme.md`. Push Enter. | `less` shows the file. In window mode, `less` opens in a terminal emulator. In terminal mode, `less` uses the terminal. Push `q` to go back. | |
| 16 | Double-click `notes.txt`. | `xdg-open` opens the file with the default program for text. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Do the tab changes, the swap and the menus respond immediately? | |
| Layout | Is the tab bar in the bottom border clear? Are the menus clear? | |
| Colors | Is the active tab easy to see in each theme? | |
| Keys | Do the keys operate as in Double Commander? | |

## Other notes

The user approved all tests and the look and feel. The user asks for a
better UI for the file associations. With this UI, the user can easily
change the associations of the system.

## Changes from this UAT

No changes are necessary for this UAT. The request for a UI for the
file associations is a new task in `docs/PLAN.md`, in the section
"File associations".
