# UAT 14: icons

| Subject | Value |
|---|---|
| Milestone | 14, icons |
| Commit | `26a4ba4` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Window mode has a built-in Nerd Font. Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Look at the panels in window mode. | Each row has an icon in front of the name. The `..` row has an arrow. Directories have a folder icon in the color of the directories. | |
| 2 | Look at files with the extensions `rs`, `png`, `pdf`, `zip`, `mp3`, `md` and `toml`. | Each type has a different icon. Rust is orange, images are purple, archives are yellow. | |
| 3 | Look at an executable file, a symbolic link and a broken link. | The executable file has a terminal icon. The link has a link icon. The broken link has a broken chain icon. | |
| 4 | Move the cursor and mark entries with Insert. | The icons stay in their column. The cursor line has no gap under the icon. The name gets the marked color. | |
| 5 | Make the window narrow, then wide. | The columns stay aligned. The name column is two columns narrower than before. | |
| 6 | Push Alt+Q. Move the cursor to a directory. | The preview panel shows the entries of the directory with icons. | |
| 7 | Add `icons = false` to `~/.config/tuifile/config.toml`. Save the file. | The icons go away immediately. Remove the line again. The icons come back. | |
| 8 | Start `target/release/tuifile --terminal /tmp/tuifile-uat`. | The panels have no icons. | |
| 9 | Add `icons = true` to the config. Use a terminal with a Nerd Font. | The panels in the terminal show the icons. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the program respond immediately? | |
| Layout | Are the icons aligned with the names? | |
| Colors | Are the colors of the icons easy to see in each theme? | |
| Icons | Are the icons correct for each type? Which types need an icon? | |

## Other notes

The user approved the icons in the conversation.

## Changes from this UAT

- Use the Nerd Font of tuistatus. The window has a built-in Symbols
  Nerd Font Mono. Commit `26a4ba4`.
