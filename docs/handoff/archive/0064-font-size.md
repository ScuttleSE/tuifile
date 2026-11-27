# Handoff 0064: The config key font_size

## Goal

Let the user set the size of the font in the config file. Before this
step, only the variable `TUIFILE_FONT_SIZE` set it, and only in the
window.

## Commits

- `bedb3e1` config: Add the key font_size

## State

- `tuifile-core`: `Config` has the key `font_size`. The value is a
  whole number from 4 to 100. Other values are an error.
  `Config::font_size()` gives the size. The default is
  `DEFAULT_FONT_SIZE`, 15. The template of `edit_config` shows the key.
- `tuifile`: the app has `font_listener`. The app calls it at the start
  and after a reload that changes `font_size`. Window mode writes the
  size to `Shared`. The window reads it in each frame and calculates
  the cells again. Thus a reload changes the size immediately.
  `TUIFILE_FONT_SIZE` has priority over the config.
- `tuifile-view`: the size is in a static value in `views.rs`. The
  viewer reads the config before the first frame and before it loads
  each file. When the size changes, the viewer applies it to the style.
  The viewer does not read `TUIFILE_FONT_SIZE`.
- `README.md` and `docs/PLAN.md` tell the key. The README tells the
  user to put the keys before the first section.
- Tests: `parse_font_size`, `font_listener_gets_the_font_size` and
  `font_size_is_none_until_set`. All checks pass. The release is
  `v0.1.33`.
- The user had the key `editor` after `[open]`. TOML put the key in
  `[open]`. The agent moved the key in the config of the user. A
  backup is in `/tmp/opencode/config.toml.bak`.

## Open problems

- The user did not test `font_size` in the window or in the viewer.
- A key such as `editor` after a section header is a pattern of that
  section. The program shows no warning. A check can warn when a
  pattern of `[open]` is the name of a key, for example `editor`.
- The viewer changes the size only when it loads a file.
- The open problems of handoff 0063 continue.

## Next step

Ask the user to test `font_size`. Set `font_size = 20` in the config.
Make sure that the window changes without a restart. Open a file with
F3 and make sure that the viewer uses the same size. Then ask the user
if the program must warn about keys in the wrong section. When the
user agrees, add the warning to `Config::parse` with a test.

## Files to read

- `crates/tuifile-core/src/config.rs`: the key and the check.
- `crates/tuifile/src/window/mod.rs`: the font size of the window.
- `crates/tuifile-view/src/views.rs`: the font size of the viewer.
- `docs/handoff/archive/0063-uat-15-approved.md`: the other open problems.
