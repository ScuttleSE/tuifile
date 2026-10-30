# UAT NN: <milestone or step>

| Subject | Value |
|---|---|
| Milestone | <No. and name> |
| Commit | `<hash>` |
| Result | Open |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Run these commands:

    cargo build --release
    cargo xtask demo-dir /tmp/tuifile-uat
    target/release/tuifile /tmp/tuifile-uat

<Other conditions, for example the terminal or a Sway rule.>

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | <action> | <what the user must see> | |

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

<The agent writes the changes and their commits here.>
