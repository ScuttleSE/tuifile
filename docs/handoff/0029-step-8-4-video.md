# Handoff 0029: step 8.4, video

## Goal

Show video files with a thumbnail and metadata. A key plays the video
with `mpv`. A message gives the name of a missing tool.

## Commits

- `9d5f413` view: Show video thumbnail and metadata
- `6e6abf0` view: Add a key to play a video with mpv
- The commit of this handoff: docs: Write handoff 0029

## State

- The module `crates/tuifile-view/src/load/video.rs` loads video files.
  The function `is_video` gives `Kind::Video` when the extension and the
  magic bytes agree. The formats are mp4, m4v, mkv, webm, avi, mov, wmv,
  flv, mpg, mpeg, ts and ogv.
- `ffprobe` gives JSON. `parse_probe` makes the key and value list:
  title, container, duration, size, bit rate, and one entry for each
  video, audio and subtitle stream.
- `ffmpegthumbnailer -s 1024 -t 10%` makes the thumbnail. When it is
  missing or fails, `ffmpeg` takes one frame at 10 percent of the
  duration. The `image` crate decodes the PNG.
- The module `crates/tuifile-view/src/load/tool.rs` has the helper
  `run_with_timeout(cmd, timeout, cancel)`. It closes stdin, reads
  stdout and stderr in threads, and kills the child on timeout or when
  the cancel flag is true. It returns `ToolError::Missing`, `Timeout`,
  `Cancelled` or `Failed`. The function `missing_message` makes the
  text for a missing tool. Step 8.5 must reuse this helper.
- The time limit is 10 s for `ffprobe` and 20 s for a thumbnail tool.
- A video in an archive goes to a temporary file with the original
  extension. The limit is 512 MiB. A longer file shows no details and a
  note. The loader removes the temporary file when it ends.
- `Content::Video(VideoDoc)` has the list, the thumbnail and the local
  path. The function `media_view` in `views.rs` shows the audio view and
  the video view.
- Enter or F5 plays the video. The function `play` starts `mpv -- <path>`
  with no standard streams, in its own process group. A thread waits for
  its end. The click on the F5 slot plays too. The status line shows
  "Playing in mpv." or an error message.
- A video in an archive has no playback. A message tells the user to
  copy the file out first.
- Tests cover the classification, the JSON parsing, the frame rate, the
  duration, the timeout, the cancel and the missing tool messages. One
  test uses a real file made with `ffmpeg`. Tests that need a tool skip
  when the tool is missing.
- The user did not see the video view in the window yet. UAT 08
  includes it.

## Open problems

- A video file with a wrong extension shows in the hex view.
- The ffprobe call reads the metadata of a file that can be slow on a
  network file system. The time limit stops it after 10 s.
- The key `P` stays "previous". It does not play.
- The open problems of handoffs 0026, 0027 and 0028 stay open.

## Next step

Do step 8.5 of milestone 8. Add previewers from the config in
`tuifile-core` and `tuifile-view`. A pattern gives a command. The viewer
shows the text or image output. A time limit stops the command. Use
`load::tool::run_with_timeout`. The step is complete when all checks pass
and tests cover the new code.

## Files to read

- `docs/PLAN.md`: the sections "Viewer" and "File associations".
- `crates/tuifile-view/src/load/tool.rs`: the helper with a time limit.
- `crates/tuifile-view/src/load/video.rs`: an example of tool calls.
- `crates/tuifile-view/src/load/mod.rs`: the content types and `load`.
- `crates/tuifile-core/src/config.rs`: the config sections.
