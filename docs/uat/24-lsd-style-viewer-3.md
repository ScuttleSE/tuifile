# UAT 24: lsd style, file colors and viewer, part 3

| Subject | Value |
|---|---|
| Milestone | 19. lsd style, file colors and viewer, part 3 |
| Commit | `461fd05` and the changes |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    sh scripts/uat24-git.sh
    target/release/tuifile /tmp/tuifile-git

Write this text in `~/.config/tuifile/config.toml`. Keep a copy of the
old file. The program reads the file again when you save it.

    [panel]
    style = "lsd"

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Look at the panel in `/tmp/tuifile-git`. | The columns are Name, Ext, Size and Date, as in the classic style. The sizes have the size colors. The dates of the new files have the color of "less than one hour". The names have the colors of their file groups. | |
| 1a | Add `columns = ["permissions", "user", "group", "size", "date", "git", "name"]` to `[panel]`. Save. Use this list in tests 2 to 7. | The columns are permissions, user, group, size, date, Git status and name. The parent row `..` shows only the name. | |
| 2 | Look at the permissions. | `r` has the OK color, `w` the Warn color, `x` the Crit color and `-` a dim color. | |
| 3 | Look at the Git column, approximately one second after the read. | `changed.txt` shows `-M`. `new.md` shows `-N`. `kept.txt` shows `--`. | |
| 4 | Look at `broken`. | The row shows `broken -> /nonexistent`. The name and the target are red (Crit). | |
| 5 | Look at the sizes and the dates. | The small files have the color of small sizes. The dates of the new files have the color of "less than one hour". | |
| 6 | Make the window narrow until the panel is approximately 40 columns wide. | Columns go away from the left. The name always has 12 columns or more. | |
| 7 | Click the headers Size, Date and Name. Then click Perm, User, Group and Git. | The first three headers change the sort order. The other headers do nothing. | |
| 8 | Add `date = "relative"`, `size = "bytes"` and `permissions = "octal"` to `[panel]`. Save. | The dates show for example `2 minutes ago`. The sizes show bytes with commas. The permissions show for example `0644`. | |
| 9 | Add `columns = ["permissions", "size", "git", "name"]` to `[panel]`. Save. | Only these four columns show, in this order. | |
| 10 | Add this text and save: `[[file_group]]`, `name = "notes"`, `pattern = "*.md;*.txt"`, `color = "#f5c2e7"`. | The names of `.md` and `.txt` files are pink. | |
| 11 | Change `pattern` to `"["`. Save. | A dialog shows the config error. The panel keeps the old colors. | |
| 12 | Set `style = "classic"`. Save. | The columns Name, Ext, Size and Date show as before. The names have the old colors. | |
| 13 | Set `style = "lsd"` again. Open `/tmp/tuifile-uat`. Look at the names and the icons of images, archives and code files. Compare with `lsd -l` in a terminal with a Nerd Font. | Each group of files has the color of its icon. The icons are the same as in lsd. | |
| 14 | Go to `/tmp/tuifile-git`. Push Shift+F3 on `latin1.txt`. Push `e`. | The encoding menu opens. It shows "Automatic" and 12 encodings. | |
| 15 | Select windows-1251 and push Enter. Then open the menu again and select windows-1252. | The text changes with each encoding. The top bar shows the encoding. windows-1252 shows `héllo wörld`. | |
| 16 | Push `l` two times. | The line numbers go away, then come back. | |
| 17 | Push `]` some times, then `[` some times. | The viewer shows the next file and the previous file in the order of the names. It skips directories. At the last file, the status bar shows "This is the last file." | |
| 18 | Open an image in `/tmp/tuifile-uat` with Shift+F3. Push `r` four times. Then push Shift+`r`. | Each `r` turns the image 90 degrees clockwise. After four turns, the image is as at the start. Shift+`r` turns it counterclockwise. The file does not change. | |
| 19 | Push `]` to show the next image. | The new image has no rotation. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the panel scroll smoothly in the lsd style in the directory with 100,000 entries? | |
| Layout | Are the widths of the lsd columns good? The widths are fixed: user and group 8, size 5 or 14, date 16 or 14. | |
| Colors | Are the column colors easy to read in each theme? | |
| Keys | Are `e`, `l`, `r`, `[` and `]` good keys in the viewer? | |

## Questions

| No. | Question | Answer |
|---|---|---|
| Q1 | The rotation also applies to PDF pages and to video thumbnails. Do you want this? | |
| Q2 | A renamed file shows `R` on the new name. The old name does not show. Is this correct? | |
| Q3 | The program reads the names of the owners only from `/etc/passwd` and `/etc/group`. Users from LDAP show as numbers. Is this sufficient? | |
| Q4 | A UTF-16 file without a byte order mark shows as hex. Thus it has no encoding menu. Is this sufficient? | |

## Other notes

The user approved the UAT. The user did not answer Q1 to Q4. Thus the current behavior stays.

## Changes from this UAT

| No. | Change | State |
|---|---|---|
| C1 | The lsd style keeps the classic columns. It changes only the colors and the icons. The key `columns` adds the columns of `lsd -l`. | Done |
| C2 | The lsd style uses the icons of lsd for each name and extension. | Done |
