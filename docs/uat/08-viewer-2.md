# UAT 08: the viewer, version 2

| Subject | Value |
|---|---|
| Milestone | 8: the viewer, version 2 |
| Commit | `6560ce5` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

The result is Approved. The user approved the look and feel on
30 October 2026. The user found no problems.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

Do the preparation of UAT 07 for Sway (the rules `floating enable` and
`no_focus` for `tuifile-view`).

These tools are necessary for the tests:

- `ffmpeg`, `ffprobe` and `mpv` for the video tests (tests 12 and 13).
  `ffmpegthumbnailer` is optional. `cargo xtask demo-dir` also uses
  `ffmpeg` to make the video and the JPEG file.
- `column` for the previewer test (test 14). It is part of `util-linux`.
- `pdftoppm` is optional. The PDF tests do not need it.

The demo directory has the subdirectory `/tmp/tuifile-uat/viewer2`. The
command `demo-dir` prints a note when it skips a file. In this UAT, "Go
to `viewer2`" means: open the directory `/tmp/tuifile-uat/viewer2` in
the active panel of tuifile. Put the cursor on a file. Push F9 one time
to start follow mode. The viewer shows each cursor file. Push Shift+F3
to open a file in focused mode. Use focused mode for the tests that need
keys in the viewer. Click the viewer window to give it the keyboard
focus. Push Esc to close it.

The viewer reads the file `~/.config/tuifile/config.toml` for each file
that it loads. Test 14 needs these lines at the end of that file. Make
the file when it does not exist. The file
`/tmp/tuifile-uat/viewer2/previewer-config.toml` has the same lines.

    [[preview]]
    pattern = "*.csv"
    command = "column -t -s , %f"

Remove the lines after the UAT when you do not want the previewer.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Go to `viewer2`. Push F9. Put the cursor on `sample.md`. | The viewer opens in less than 1 second. It shows the Markdown rendered. You see large headings, a bullet list with a nested entry and a numbered list. You see a table, two code blocks, a quotation and two links. The text uses the colors of the theme. The top bar shows the file type. | |
| 2 | Push Shift+F3 on `sample.md`. Click the viewer. Push `M`. Push `M` again. Push F5. | `M` shows the source text with the characters `#`, `**` and the pipes of the table. The second `M` shows the rendered view again. F5 does the same as `M`. In the source view, `/` and `n` search. The change is immediate. | |
| 3 | Push Esc. Put the cursor on `valid.json`, `sample.toml` and `sample.yaml`. | Each file shows formatted, with one value on each line and an indent. The top bar shows "JSON (formatted)", "TOML (formatted)" and "YAML (formatted)". The colors of the syntax show. | |
| 4 | Put the cursor on `invalid.json`. | The viewer shows the original text with a note in the top bar that tells that the JSON is not valid. The viewer does not stop. | |
| 5 | Put the cursor on `sample.pdf`. Push Shift+F3. | The first page shows in less than 1 second: a frame, the text "Page 1 of 5" and one line of text. The top bar shows "Page 1 of 5". The function key bar shows "Next" and "Prev". | |
| 6 | In the PDF window, push `n`, then Right, then PageDown. Push `p`, then Left, then PageUp. | Each key in the first group goes to the next page. The top bar counts up to "Page 4 of 5". Each key in the second group goes back. The old page stays until the new page is ready. The change takes less than 0.5 seconds. | |
| 7 | Push End, Home, F5 and F6. Push `+`, `-` and `0`. | End shows "Page 5 of 5". Home shows "Page 1 of 5". F5 goes to page 2. F6 goes back to page 1. `+` and `-` zoom. `0` fits the page. The zoom resets when the page changes. At page 5, `n` does not go further. At page 1, `p` does not go back. | |
| 8 | Close the viewer. Put the cursor on `tagged.wav` with follow mode on (F9). Make the viewer window wide, more than 1000 pixels. | The viewer shows a list of tags: title "Demo Tone", artist "tuifile", album "Test Album", year 2026, track 3, genre "Test". It shows also codec, duration (2 s), sample rate (44100 Hz), bit depth (16) and channels (1). The cover shows left of the list. The cover is a gradient from blue-gray to yellow. | |
| 9 | Make the viewer window narrow, less than 600 pixels. | The cover moves above the list. Nothing is cut at the right. The change is immediate. | |
| 10 | Put the cursor on `sample-font.ttf`. If the file is not there, the demo directory has no font. Skip tests 10 and 11. | The viewer shows a sample of the font: a pangram and the alphabet in many sizes, in the color of the text of the theme. The top bar shows the family, the style and the number of glyphs. | |
| 11 | Push Alt+T in tuifile. Select a light theme. Then select a dark theme. | The font sample changes its color to the text color of each theme at once. The sample does not flicker and does not load again. | |
| 12 | Put the cursor on `clip.mp4`. | The viewer shows a thumbnail of a test pattern (colored bars and a counter) and a list. The list has the container, the duration (3 s), the size, one video stream (320x240, 25 fps) and one audio stream. The video shows in less than 2 seconds. The function key bar shows "Play". | |
| 13 | Push Shift+F3 on `clip.mp4`. Click the viewer. Push Enter. Close mpv. Push F5. | Enter starts `mpv`, and the status line shows "Playing in mpv." The video plays for 3 seconds with a sound. The viewer stays open. F5 plays it again. | |
| 14 | Add the lines of the previewer to the config (see "Preparation"). Put the cursor on `table.csv`. | The viewer shows the table as aligned columns (the output of `column`). The top bar shows "preview, UTF-8: column -t -s , table.csv" with the full path. Without the lines, the viewer shows the csv text with commas. | |
| 15 | Push Shift+F3 on `table.csv`. Click the viewer. Push `H`. Push `H` again. | `H` shows the bytes of the file in hex: the offset, the bytes and the ASCII text "name,size,type", not the aligned columns. The second `H` goes back to the output of the previewer. | |
| 16 | Add a bad line to the config, for example `command = ""` in a `[[preview]]` entry. Put the cursor on `table.csv`. Then remove the bad line. | The viewer shows the built-in preview of the csv file with a note in the top bar. The viewer shows no error dialog. This test is optional. | |
| 17 | Put the cursor on `large-40mb.txt` with follow mode on. | The window shows the first lines in less than 1 second, without a visible wait. The lines have numbers (`00000000 line of the large text file, 40 bytes`). The top bar shows a note: "Large file: no syntax colors, no wrap." The text has one color. | |
| 18 | Push Shift+F3 on `large-40mb.txt`. Click the viewer. Push `w`. Push End. Push Home. Scroll with the mouse wheel and with PageDown, one second for each. | `w` does not wrap the lines (no wrap for a large file). End shows the last lines (`00999999`) at once. Home goes back at once. The scroll is smooth. The window does not freeze. | |
| 19 | Push `/`. Write `00999999`. Push Enter. | The bottom bar shows "Searching…" at once. The window stays free: the mouse wheel and the keys work during the search. The search can take some seconds. Then the match shows in the accent color near the end of the file. | |
| 20 | Push `/`. Write `no such text`. Push Enter. Push Esc before it ends, then push `/` and a new text. | The search for a text that is not in the file shows "Searching…" and then a message that tells that there is no match. A new search cancels the old search. The window does not freeze. | |
| 21 | Put the cursor on `rotated.jpg`. If the file is not there, the demo directory has no JPEG. Skip this test. | The image shows upright: a portrait image, 200 pixels wide and 320 high. You can read the text of the test pattern. The top bar shows 200x320. | |
| 22 | Put the cursor on each file of `viewer2` with F9 on, one after the other. Push Down quickly, 10 times. | The viewer follows the cursor. It shows the last file and skips the files in between. The viewer does not freeze. A Markdown file, a JSON file and a text file show in less than 0.3 seconds. A PDF page, a cover and a font show in less than 1 second. A video thumbnail shows in less than 2 seconds. tuifile keeps the focus. | |
| 23 | Move the cursor from `large-40mb.txt` to `sample.pdf` and back. | The 47 MB file shows each time in less than 1 second. tuifile does not wait for the viewer. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the viewer show each file type fast in follow mode? Does a large file open at once? | |
| Layout | Are the Markdown view, the PDF page, the audio view and the video view clear? Does the cover move correctly? | |
| Colors | Do the Markdown view, the font sample and the formatted text use the colors of the theme? | |
| Keys | Are `n`, `p`, the arrow keys, F5, F6, `M`, `H` and Enter easy to use? | |

## Known limits

These problems are known. Do not write them as errors.

- The format of TOML and YAML removes the comments. A YAML file with
  more than one document shows as not valid.
- Code blocks in Markdown have no syntax colors. Relative image links
  in Markdown do not show.
- `hayro` does not open encrypted PDF files. A page change renders the
  page again. The viewer does not show the text of a PDF and cannot
  search in it.
- The font sample shows only the first font of a `ttc` file. It does not
  use shaping, and it can be cut at the right for a wide font.
- The audio view has no playback. The viewer reads an audio file or a
  PDF into memory (limit 256 MiB).
- A video file with a wrong extension shows in the hex view. A video in
  an archive has no playback. The key `P` does not play.
- The viewer does not show the errors of `[[preview]]`. The log has
  them. The viewer removes the SGR colors of a previewer.
- A large text file has no syntax colors and no wrap. A program that
  cuts the file while the viewer shows it can stop the viewer.
- The search in a file of 50 MB takes some seconds. A key does not
  cancel it. A new search does.
- The EXIF panel shows the field Orientation. WebP files show no EXIF
  fields.

## Other notes

The user found no problems. The TUI passes.

## Changes from this UAT

None. The user found no problems.
