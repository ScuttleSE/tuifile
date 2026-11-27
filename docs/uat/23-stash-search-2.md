# UAT 23: Stash and search, part 2

| Subject | Value |
|---|---|
| Milestone | 18. Stash and search, part 2 |
| Commit | `e90e2b9` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Open `search2` in the left panel. Start each search in `search2`
unless the test tells a different directory. Ctrl+W closes a result tab.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Push Alt+F7. | The find dialog opens. The fields are Name, Text, two checkboxes, Size, Age, Permissions, Depth and Template name. The buttons are Find, Load, Save and Cancel. | |
| 2 | Write `>1M` in Size. Push Enter. | A result tab opens in the right panel. It shows only `big.bin`. | |
| 3 | Push Alt+F7 in `search2`. Write `*.log` in Name and `>1y` in Age. Push Enter. Then do the same with `<1d`. | The first search shows only `old.log`. The second search shows only `recent.log`. | |
| 4 | Push Alt+F7. Write `*.*` in Name and `??x??????` in Permissions. Push Enter. | Only `run.sh` shows. | |
| 5 | Push Alt+F7. Write `7f 45 4c 46` in Text. Push Space on "The text is hexadecimal bytes". Push Enter. | Only `fake.elf` shows. | |
| 6 | Push Alt+F7. Write `*.rs` in Name and `todo` in Text. Push Space on "Find the files without the text". Push Enter. | Only `done.rs` shows. | |
| 7 | Push Alt+F7. Write `*.txt` in Name and `2` in Depth. Push Enter. | Only `a/shallow.txt` shows. `a/b/c/deep.txt` does not show. | |
| 8 | Write `>big` in Size, then push Enter. Write `rwz` in Permissions, then push Enter. | The status bar shows an error that tells the correct form. No result tab opens. | |
| 9 | Push Enter on `inside.tar.gz`. Push Alt+F7. Write `needle` in Text. Push Enter. | The dialog shows "Search in" and the path of the archive. The result tab shows `docs/needle.txt`. The title shows the path of the archive. | |
| 10 | In the result tab of test 9, push F3 on `docs/needle.txt`. Then push F8. Then push F5 and Enter. | F3 shows the text "a needle in the archive". F8 shows the read-only error. F5 extracts the file to the other panel. | |
| 11 | Push Alt+F7. Write `*.log` in Name and `logs` in Template name. Push Save. | The dialog opens again. The line "Templates: logs" shows. The status bar tells that the template is saved. | |
| 12 | Clear the field Name. Write `logs` in Template name. Push Load. | The field Name shows `*.log` again. | |
| 13 | Push Esc. Quit tuifile with F10. Start it again. Push Alt+F7. | The line "Templates: logs" shows. | |
| 14 | Write `logs` in Template name. Clear the field Name. Push Save. | The status bar tells that the template is removed. The line "Templates" does not show. | |
| 15 | In `search2`, put the cursor on `run.sh`. Push Alt+A. Mark `todo.rs` and `done.rs` with Insert. Push Alt+A. | The status bar tells the number of added entries and the number of entries in the stash. After the second push, the stash has 3 entries. | |
| 16 | Do the search of test 7 again. In the result tab, push Alt+A on `a/shallow.txt`. | The stash has 4 entries. | |
| 17 | Push Alt+S. | A tab "Stash" opens in the active panel. The title is "Stash · 4 entries". Each name is the full path. | |
| 18 | Open the menu Commands. | The choices "Add to stash", "Show stash" and "Remove from stash" are after "Jobs". | |
| 19 | In the stash tab, push Backspace. Push F7. Push F5 in the other panel to the stash tab. | Backspace does nothing. F7 shows an error. A copy to the stash shows an error. | |
| 20 | In the stash tab, mark all with Ctrl+A. Push F5 and Enter. | The other panel gets `run.sh`, `todo.rs`, `done.rs` and `shallow.txt`. | |
| 21 | In the stash tab, push Alt+Delete on `done.rs`. | The entry goes from the stash. The file `search2/done.rs` still exists. | |
| 22 | Push Enter on `inside.tar.gz`. Push Alt+A on `docs`. Push Alt+S. Push F8 on any entry. | The stash shows the archive entry with the path of the archive. F8 shows the read-only error, because one entry is in an archive. | |
| 23 | Delete `search2/run.sh` in a different panel. Go back to the stash tab. Push Ctrl+R. | `run.sh` does not show in the stash. | |
| 24 | Do tests 2, 9 and 17 again in terminal mode with `--terminal`. | The dialog, the result tabs and the stash tab have the same layout and the same keys. | |
| 25 | Optional. Start `cargo xtask demo-server`. Connect with Ctrl+F. Push Alt+F7 on the server and search for a text. | The result tab shows the files on the server. F3 shows a result. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? Is a search in the archive fast? | |
| Layout | Is the find dialog clear with nine fields? Is the stash tab clear? | |
| Colors | Is the theme easy to read? | |
| Keys | Are Alt+A, Alt+S and Alt+Delete good keys for the stash? | |

## Questions for the user

| No. | Question | Answer |
|---|---|---|
| Q1 | The stash is only in memory. Must the state file keep the stash? | No. The stash stays only in memory. |
| Q2 | The syntax of Size and Age is `>N` and `<N`. Is this syntax clear? Do you want a date, for example `>2026-01-01`, in Age? | |
| Q3 | Are the templates in the find dialog easy to use? Do you prefer a menu of templates? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

None. The user approved the UAT without changes.
