# Handoff 0032: milestone 8, UAT 08

## Goal

Prepare UAT 08 for milestone 8. Add test data to `cargo xtask demo-dir`.

## Commits

- `6560ce5` xtask: Add test data for milestone 8
- The commit of this handoff: docs: Write UAT 08 and handoff 0032

## State

- All steps 8.1 to 8.6 are complete. All checks pass.
- `cargo xtask demo-dir` makes the directory `viewer2/`. It has
  `sample.md`, `valid.json`, `invalid.json`, `sample.toml`,
  `sample.yaml`, `sample.pdf` (5 pages), `tagged.wav` (ID3 tags and a
  BMP cover), `table.csv`, `previewer-config.toml` and
  `large-40mb.txt` (47 MB, 1,000,000 lines).
- The command copies a system font to `sample-font.ttf`. It calls
  `ffmpeg` for `clip.mp4` and `rotated.jpg` (EXIF orientation 6). It
  prints a note when it skips one of them. The code is in
  `xtask/src/demo8.rs`. No new crate.
- `docs/uat/08-viewer-2.md` has 23 tests, the look and feel table and
  the section "Known limits". The result is Open.
- The user did not do UAT 08 yet.

## Open problems

- The open problems of handoffs 0026 to 0031 stay open. The section
  "Known limits" of the UAT lists them.
- The user must install `ffmpeg`, `mpv` and `column` for some tests.

## Next step

The user does UAT 08. Do not start milestone 9. Write each problem as a
task in "Changes from this UAT" in `docs/uat/08-viewer-2.md`. Fix the
problems and commit each fix alone. When the user approves, set the
result to "Approved" and set milestone 8 to "Complete" in
`docs/STATUS.md`.

## Files to read

- `docs/uat/08-viewer-2.md`: the tests and the results of the user.
- `docs/handoff/0031-step-8-6-large-text.md`: the latest step.
- `xtask/src/demo8.rs`: the test data.
