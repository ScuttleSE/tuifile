# UAT 13: drag and drop

| Subject | Value |
|---|---|
| Milestone | 13: drag and drop |
| Commit | `26aacce` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    mkdir -p /tmp/tuifile-uat-drop
    target/release/tuifile /tmp/tuifile-uat

Use Sway. Put the window of tuifile and a file manager, for example
Nautilus or Thunar, next to each other. Open
`/tmp/tuifile-uat-drop` in the file manager. Also open Firefox with a
page that has a file upload field.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Push the left button on a file in tuifile. Move the pointer to the file manager. Release the button. | The pointer shows a drag. The file manager copies the file. The file stays in tuifile. | |
| 2 | Mark three files with Insert. Drag one of the marked files to the file manager. | The file manager copies the three files. | |
| 3 | Drag a file that has no mark while other files have marks. | The file manager copies only that file. | |
| 4 | Drag a file from tuifile to the upload field in Firefox. | Firefox shows the name of the file in the field. | |
| 5 | Drag the row `..`. | No drag starts. | |
| 6 | Drag a file from the file manager to an empty part of the inactive panel. | The panel becomes the active panel. The dialog "Copy" opens. It shows the directory of the panel. | |
| 7 | Push Enter in the dialog of test 6. | The copy job runs. The file shows in the panel. The file is still in the file manager. | |
| 8 | Drag a file from the file manager to a directory entry in a panel. | The dialog "Copy" shows the path of that directory. | |
| 9 | Drag a file from the left panel to a directory entry in the right panel. | The dialog "Copy" opens with that directory. | |
| 10 | Do test 9 again, but push Shift before you release the button. | The dialog "Move" opens. | |
| 11 | Drag a file to an entry in its own panel that is not a directory. | Nothing occurs. The file is in that directory already. | |
| 12 | Push F5 to open a dialog. Drag a file from the file manager to tuifile. | The dialog stays. The status bar shows "Close the dialog before you drop files". | |
| 13 | After the tests 1 to 12, click on entries and drag with the right button. | The cursor moves and the marks change as before. No button stays down. | |
| 14 | Run `target/release/tuifile --terminal` in foot or kitty. Drag a file from the file manager to the terminal. | The dialog "Copy" opens. It shows the directory of the active panel. | |
| 15 | In the terminal of test 14, drag an entry from the left panel to the right panel with the left button. | The dialog "Copy" opens with the directory of the right panel. | |
| 16 | In the terminal of test 14, paste normal text with Ctrl+Shift+V. | Nothing occurs. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Does the drag start immediately when the pointer moves to a different cell? | |
| Layout | Is the dialog after a drop clear? | |
| Keys | Do the drag and the Shift key operate as in Double Commander? | |

## Other notes

The agent tested the tests 1, 6, 7, 8 and 9 in a headless Sway with a
GTK window. The agent could not test the drop on a terminal. Test 14
is the first test of it.

## Changes from this UAT

- [x] Test 14: a drop on Terminator gave the text `file://…` in the
  command line. It did not open the dialog "Copy". Terminator types the
  URIs and does not paste them. Now Enter on a command line with only
  `file://` URIs opens the dialog "Copy". Commit `323a6b6`.
- [x] Test 14: after a drop, the keyboard focus stays in the source
  program. Click the terminal before you push Enter. This is not a
  problem of tuifile.

The user approved this UAT. Milestone 13 is complete.
