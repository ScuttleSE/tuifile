# UAT 04: config, keymap changes and themes

| Subject | Value |
|---|---|
| Milestone | 4: config, keymap changes, themes and theme menu |
| Commit | `a3de91f` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat

These tests use a separate config directory. Your own config does not
change. Make the config directory with these commands:

    mkdir -p /tmp/tuifile-uat-config/tuifile/themes
    printf 'base = "mocha"\naccent = "#f5c2e7"\n' \
      > /tmp/tuifile-uat-config/tuifile/themes/pink.toml
    printf 'fg = "red"\n' \
      > /tmp/tuifile-uat-config/tuifile/themes/broken.toml
    export XDG_CONFIG_HOME=/tmp/tuifile-uat-config

Do the tests in window mode first. Then do tests 3, 4 and 5 again with
`--terminal`, in a terminal with true color.

Start the program with this command:

    target/release/tuifile /tmp/tuifile-uat

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Start the program. | The dialog "Config errors" shows one error for `broken.toml`. The message gives the line and the reason on one or two lines. | |
| 2 | Push Enter. | The dialog closes. The panels use the last theme. On the first start, the theme is `phosphor`. | |
| 3 | Push Alt+T. | The theme menu opens in the middle of the screen. It shows nine rows: eight built-in themes, then `pink`. The current theme has the marker `▸`. Each row shows a sample "Aa" and five colors. | |
| 4 | Push Down three times, slowly. | Each push changes the colors of the full screen immediately, with no flicker. In window mode, the background of the window also changes for `mocha` and the themes after it. | |
| 5 | Push Esc. | The menu closes. The old theme comes back. | |
| 6 | Open the menu. Click `latte` one time. | The screen shows `latte`. The menu stays open. | |
| 7 | Turn the mouse wheel in the menu. Then double-click `pink`. | The wheel moves the selection. The double click keeps `pink` and closes the menu. | |
| 8 | Push F10. Start the program again. | The program starts with `pink`. | |
| 9 | Write this file: `printf 'theme = "amber"\neditor = "nano"\n[keys]\n"ctrl+h" = "none"\n"alt+h" = "toggle_hidden"\n"f11" = "explode"\n' > $XDG_CONFIG_HOME/tuifile/config.toml`. Start the program. | The dialog "Config errors" shows the errors for `broken.toml` and for the action "explode". The theme is `amber`. | |
| 10 | Push Ctrl+H. Then push Alt+H. | Ctrl+H does nothing. Alt+H shows or hides the hidden files. | |
| 11 | Put the cursor on a text file. Push F4. | The file opens in `nano`. In window mode, `nano` opens in a terminal emulator. | |
| 12 | Write `editor = 3` in the config. Start the program. | The dialog shows the error and the line number. The program uses the default settings. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the theme change immediately when the selection moves? | |
| Layout | Is the theme menu clear? Is the error dialog easy to read? | |
| Colors | Are all eight themes easy to read? Is `latte` easy to read on a light background? | |
| Keys | Is Alt+T a good key for the theme menu? | |

## Other notes

- The labels of the function key bar do not change after a keymap
  change.
- When the config has `theme`, the theme menu does not change the theme
  at the next start.

The user did all tests. All tests are OK. The look and feel is OK.

## Changes from this UAT

None. The user found no problems.
