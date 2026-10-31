# UAT 16: The help screen and the icon colors

| Subject | Value |
|---|---|
| Milestone | None. Two small features. |
| Commit | `a31b104` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Do tests 1 to 8 in window mode. Do test 9 with `--terminal` and
`icons = true` in the config.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Push F1. | The help screen opens immediately. It shows a filter line, a list of keys and a hint line. The list has group headers, for example "Panels" and "Viewer". | |
| 2 | Look at the rows of the group "Panels". | Each row shows the keys at the left and a description at the right. F5 has the description of the copy. | |
| 3 | Push Down, PgDn, End and Home. Turn the mouse wheel. | The list scrolls. Home goes to the first row. End goes to the last row. | |
| 4 | Type `copy`. | Only rows with "copy" in the keys or in the description show. Headers of empty groups do not show. | |
| 5 | Push Backspace four times. Then push Esc. | The full list shows again. Esc closes the help screen. | |
| 6 | Push Esc to open the menu bar. Open the menu Help. Select "Keys". | The help screen opens. | |
| 7 | Look at the icons in the panels. Find a Rust file, an image, an archive and a shell script. | Each type has a different color. The colors fit the theme. | |
| 8 | Open the theme menu. Select each theme. | The icon colors change with each theme. All icons are easy to read on the background. | |
| 9 | Start `tuifile --terminal`. Do tests 1 and 7 again. | The help screen and the icon colors are the same as in window mode. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? | |
| Layout | Are the panels, the bars and the dialogs clear? | |
| Colors | Is the theme easy to read? | |
| Keys | Do the keys operate as in Double Commander? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

None.
