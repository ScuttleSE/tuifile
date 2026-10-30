# Handoff 0028: step 8.3, audio and fonts

## Goal

Show audio tags with cover art. Show fonts with a sample text.

## Commits

- `ebd48f6` view: Show audio tags and cover art
- `012c483` view: Show fonts with a sample text
- The commit of this handoff: docs: Write handoff 0028

## State

- The module `crates/tuifile-view/src/load/audio.rs` loads audio files.
  The function `classify` gives `Kind::Audio` when the extension and the
  magic bytes agree. The formats are mp3, flac, ogg, opus, m4a, aac,
  wav, aiff, wv, ape, mpc and spx.
- The crate `lofty` 0.25 reads the tags and the properties from a byte
  buffer. The license is MIT or Apache-2.0. The limit is 256 MiB.
- `Content::Audio` has a list of keys and values and an optional cover.
  The list has title, artist, album, album artist, year, track, genre,
  codec, duration, bitrate, sample rate, bit depth and channels.
- The cover is the front cover, or else the first picture. The `image`
  crate decodes it. The function `audio::layout` puts the cover left of
  the list in a wide window and above the list in a narrow window.
- The module `crates/tuifile-view/src/load/font.rs` loads fonts. The
  function `classify` gives `Kind::Font` for ttf, otf, ttc and otc files
  with the correct magic bytes. Woff and woff2 files show in the hex
  view.
- The crate `ab_glyph` 0.2 (Apache-2.0) draws the sample in the loader
  thread. The crate `ttf-parser` 0.25 (MIT or Apache-2.0) reads the
  family, the style and the glyph count of the first font in the file.
- The sample is an `ImageDoc` with `mask` set to true. Each pixel is
  white and the alpha value is the coverage. `image_view` tints it with
  `Palette::fg`. A `colors` message changes the tint without a new load.
- The top bar note shows "family, style, N glyphs".
- Tests cover the detection, the tags from a generated WAV file, the
  cover choice, the layout, the font info and the sample render. The
  font tests use a system font and skip when there is none.
- The user did not see the audio view or the font view in the window
  yet. UAT 08 includes them.

## Open problems

- The font sample shows only the first font of a ttc file.
- The audio view has no playback. The viewer reads the whole file into
  memory. The limit is 256 MiB.
- The sample does not use shaping. Complex scripts are not correct.
- The sample is one image up to 4096 pixels wide. The pangram at 72
  pixels can be wider for some fonts. The image is cut at the right.
- The open problems of handoffs 0026 and 0027 stay open.

## Next step

Do step 8.4 of milestone 8. Add video thumbnails with
`ffmpegthumbnailer` and metadata with `ffprobe`. A key plays the video
with `mpv`. A message gives the name of a missing tool. The step is
complete when all checks pass and tests cover the new code.

## Files to read

- `docs/PLAN.md`: the section "Viewer".
- `crates/tuifile-view/src/load/mod.rs`: the content types and `load`.
- `crates/tuifile-view/src/load/pdf.rs`: an example of a tool call and
  the message for a missing tool.
- `crates/tuifile-view/src/load/audio.rs`: an example of a key and
  value list.
- `crates/tuifile-view/src/app.rs`: the keys and the state.
