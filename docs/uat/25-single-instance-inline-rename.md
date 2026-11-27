# UAT 25: Command line, single-instance mode and inline rename

| Subject | Value |
|---|---|
| Milestone | 20. Command line options, single-instance mode and inline rename |
| Commit | `cd4c0f4` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    mkdir -p /tmp/tuifile-uat/left /tmp/tuifile-uat/right

Use two terminals, A and B. In each terminal, go to `/tmp/tuifile-uat`.
Use `T=target/release/tuifile` from the root of the repository, or
give the full path.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Run `$T --help`. | The help shows `-L`, `-R`, `-P`, `-T`, `-c` and `--new-instance`. | |
| 2 | Run `$T -L left -R right -P right`. | The left panel shows `left`. The right panel shows `right`. The right panel is the active panel. Quit with F10. | |
| 3 | Run `$T left right`. | The active panel shows `left`. The inactive panel shows `right`. Quit. | |
| 4 | Select a file in the demo directory, for example `README.md`. Run `$T /tmp/tuifile-uat/README.md` with the name of the file. | The panel shows `/tmp/tuifile-uat`. The cursor is on the file. Quit. | |
| 5 | Run `$T a b c`. | The program does not start. The error tells you to give a maximum of two paths or to use `-T`. | |
| 6 | Run `$T /does-not-exist`. | The program does not start. The error gives the path. | |
| 7 | In terminal A, run `$T --terminal`. In terminal B, run `$T -c -T left right`. | Terminal B shows "Sent the paths to the tuifile that runs." and stops. Terminal A shows two new tabs in the active panel: `left` and `right`. | |
| 8 | In terminal B, run `$T -c /does-not-exist`. | Terminal A shows an error with the path in the status bar. The panels do not change. | |
| 9 | Write `single_instance = true` in `~/.config/tuifile/config.toml`. In terminal B, run `$T right`. | Terminal B stops. The active panel in terminal A shows `right`. | |
| 10 | In terminal B, run `$T --new-instance`. | A second tuifile starts. Quit it with F10. Remove `single_instance` from the config. | |
| 11 | Quit terminal A. In terminal B, run `$T -c left`. | No tuifile runs. tuifile starts in terminal B and shows `left`. | |
| 12 | Put the cursor on a file with an extension. Push F2. | The name cell of the cursor row becomes a text input with the full name. The text cursor is before the extension. No dialog opens. | |
| 13 | Type `-new`. Push Enter. | The file has the new name. The cursor stays on the file. | |
| 14 | Push Shift+F6. Push Esc. | The rename stops. The name does not change. | |
| 15 | Push F2. Push Down. Then push F2 and click on a different row. | Each time, the rename stops and the name does not change. | |
| 16 | Push F2. Type the name of a different entry in the directory. Push Enter. | The same error as in the old rename dialog shows. No file changes. | |
| 17 | Push F2 on a long name. Push End and Home. | The text scrolls so that the text cursor is always visible. | |
| 17a | Push F2 on `my-file.txt`. Push Ctrl+Left, Ctrl+Right, Ctrl+Shift+Left and Ctrl+Backspace. | The text cursor moves one word at a time. The dot and the dash separate words. Ctrl+Shift+Left selects a word. Ctrl+Backspace removes a word. | |
| 17b | Push F2. Click in the name. Drag the mouse over a part of the name. Double click a word. | The click moves the text cursor. The drag selects the text. The double click selects the word. The rename does not stop. | |
| 18 | Set `style = "lsd"` in `[panel]` in the config. Push F2. | The text input covers only the name column. | |
| 19 | Write `"ctrl+r" = "rename_dialog"` in `[keys]`. Push Ctrl+R. | The old rename dialog opens. Esc closes it. | |
| 20 | Do tests 7 and 12 in window mode (without `--terminal`). | The behavior is the same. The window does not come to the front. This is a known limit. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Do the paths of terminal B show immediately in terminal A? | |
| Layout | Is the inline text input easy to see in the cursor row? | |
| Colors | Are the text input and its cursor easy to read? | |
| Keys | Do F2 and Shift+F6 operate as in Double Commander? | |

## Questions

| No. | Question | Answer |
|---|---|---|
| Q1 | A request from a different start replaces the directory of the panel without `-T`. Do you prefer a new tab each time? | |
| Q2 | Must `single_instance` be `true` by default? | |

## Other notes

<The user writes other notes here.>

## Changes from this UAT

- C1: The inline rename must operate as a usual text field: Ctrl+arrow
  keys, Home, End and text selection with the mouse. Done.
