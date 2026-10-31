# UAT 12: releases

| Subject | Value |
|---|---|
| Milestone | 12: releases |
| Commit | `fa6410e` |
| Result | Approved |

The result is one of these values: Open, Approved, Changes necessary.

## Preparation

Open <https://git.hemmalab.se/scuttle/tuifile/releases> in a browser.
Use a terminal in a temporary directory.

## Tests

Do each test. Write OK or a note in the column "Result".

| No. | Do this | Expected result | Result |
|---|---|---|---|
| 1 | Look at the release page. | The release "tuifile 0.1.0" with the tag `v0.1.0` shows. It has two files: `tuifile-0.1.0-x86_64-linux.tar.gz` and the `.sha256` file. | |
| 2 | Read the release notes. | The notes start with "First release." A list of commit subjects follows. Each subject has a short commit hash. | |
| 3 | Download the two files. Run `sha256sum -c tuifile-0.1.0-x86_64-linux.tar.gz.sha256`. | The command prints `OK`. | |
| 4 | Run `tar xzf tuifile-0.1.0-x86_64-linux.tar.gz`. Run `tuifile-0.1.0/tuifile --version`. | The directory has `tuifile`, `tuifile-view` and `README.md`. The command prints `tuifile 0.1.0 (fa6410e)`. | |
| 5 | Run `tuifile-0.1.0/tuifile`. Push F3 on a text file. | The program and the viewer operate as before. | |
| 6 | Look at the release page after the agent pushes this UAT document. | No new release shows. The push changed only documents. | |
| 7 | Read `docs/RELEASE.md`. | The document tells the version rule, the token, the commands and how to go to 0.2.0. | |

## Look and feel

Give your opinion on these subjects. Write a note in the column "Note".

| Subject | Question | Note |
|---|---|---|
| Speed | Is the time of `cargo xtask push` with a release acceptable? | |
| Layout | Is the release page clear? | |
| Names | Are the names of the files and the tags clear? | |

## Other notes

The user wrote OK for all tests and for the look and feel. The user has no notes.

## Changes from this UAT

None.
