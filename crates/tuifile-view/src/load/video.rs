//! Video files: a thumbnail, the metadata and playback.
//!
//! The tools `ffprobe`, `ffmpegthumbnailer` and `ffmpeg` read the file.
//! Thus the loader needs a path. A file in an archive goes to a
//! temporary file first. The loader removes the temporary file when it
//! ends. The loader runs each tool with a time limit.

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};
use tuifile_core::location::Location;

use super::audio::format_duration;
use super::images::{ImageDoc, decode_image};
use super::tool::{ToolError, missing_message, run_with_timeout};
use super::{Content, Kind, LoadError, Loaded, check, extension_lower, format_size};

/// The maximum size of a video file in an archive that the viewer
/// writes to a temporary file.
pub const MAX_VIDEO_TEMP: u64 = 512 * 1024 * 1024;
/// The time limit of `ffprobe`.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// The time limit of a thumbnail tool.
const THUMB_TIMEOUT: Duration = Duration::from_secs(20);
/// The side of the thumbnail in pixels.
const THUMB_SIDE: u32 = 1024;
/// The maximum number of streams that the list shows.
const MAX_STREAMS: usize = 32;

const EXTENSIONS: [&str; 12] = [
    "mp4", "m4v", "mkv", "webm", "avi", "mov", "wmv", "flv", "mpg", "mpeg", "ts", "ogv",
];

/// The metadata and the thumbnail of a video file.
pub struct VideoDoc {
    /// The metadata as name and value.
    pub info: Vec<(String, String)>,
    /// The thumbnail, when a tool made one.
    pub thumb: Option<ImageDoc>,
    /// The local path that `mpv` plays. A file in an archive has none.
    pub play: Option<PathBuf>,
}

impl std::fmt::Debug for VideoDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VideoDoc({} fields)", self.info.len())
    }
}

/// Return true when the first bytes and the name are of a video file.
///
/// The extension and the magic bytes must agree.
pub fn is_video(head: &[u8], name: &OsStr) -> bool {
    let ext = extension_lower(name);
    if !EXTENSIONS.contains(&ext.as_str()) {
        return false;
    }
    let at = |pos: usize, magic: &[u8]| {
        head.len() >= pos + magic.len() && &head[pos..][..magic.len()] == magic
    };
    match ext.as_str() {
        "mp4" | "m4v" | "mov" => {
            at(4, b"ftyp")
                || at(4, b"moov")
                || at(4, b"mdat")
                || at(4, b"free")
                || at(4, b"wide")
                || at(4, b"skip")
        }
        "mkv" | "webm" => at(0, &[0x1a, 0x45, 0xdf, 0xa3]),
        "avi" => at(0, b"RIFF") && at(8, b"AVI "),
        "wmv" => at(
            0,
            &[
                0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0x00, 0xaa, 0x00, 0x62,
                0xce, 0x6c,
            ],
        ),
        "flv" => at(0, b"FLV\x01"),
        "mpg" | "mpeg" => at(0, &[0, 0, 1, 0xba]) || at(0, &[0, 0, 1, 0xb3]),
        "ts" => at(0, &[0x47]) && at(188, &[0x47]) && !super::is_text(head),
        "ogv" => at(0, b"OggS"),
        _ => false,
    }
}

/// The result of `ffprobe`.
#[derive(Debug, PartialEq)]
pub struct Probe {
    /// The metadata as name and value.
    pub info: Vec<(String, String)>,
    /// The duration in seconds.
    pub duration: Option<f64>,
    /// The type text for the top bar.
    pub kind: String,
}

fn number(v: &Value, key: &str) -> Option<f64> {
    match v.get(key)? {
        Value::String(s) => s.trim().parse().ok(),
        other => other.as_f64(),
    }
}

fn tag(v: &Value, key: &str) -> Option<String> {
    v.get("tags")?
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Make a frame rate as text from a fraction, for example `30000/1001`.
pub fn format_fps(rate: &str) -> Option<String> {
    let (n, d) = rate.split_once('/')?;
    let (n, d): (f64, f64) = (n.trim().parse().ok()?, d.trim().parse().ok()?);
    if d == 0.0 || n <= 0.0 {
        return None;
    }
    let text = format!("{:.2}", n / d);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{text} fps"))
}

fn stream_value(stream: &Value, kind: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(c) = stream.get("codec_name").and_then(Value::as_str) {
        parts.push(c.to_string());
    }
    match kind {
        "video" => {
            if let (Some(w), Some(h)) = (number(stream, "width"), number(stream, "height")) {
                parts.push(format!("{w}x{h}"));
            }
            let fps = ["avg_frame_rate", "r_frame_rate"]
                .iter()
                .filter_map(|k| stream.get(k)?.as_str())
                .find_map(format_fps);
            parts.extend(fps);
        }
        "audio" => {
            parts.extend(tag(stream, "language").filter(|l| l != "und"));
            if let Some(c) = number(stream, "channels") {
                parts.push(format!("{c} channel{}", if c == 1.0 { "" } else { "s" }));
            }
            if let Some(r) = number(stream, "sample_rate") {
                parts.push(format!("{r} Hz"));
            }
        }
        _ => {
            parts.extend(tag(stream, "language").filter(|l| l != "und"));
            parts.extend(tag(stream, "title"));
        }
    }
    parts.join(", ")
}

/// Make the key and value list from the JSON output of `ffprobe`.
///
/// `file_size` is the size of the file. It is the size when the output
/// has none.
pub fn parse_probe(json: &str, file_size: u64) -> Result<Probe, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let format = root.get("format").ok_or("ffprobe gave no format data")?;
    let mut info = Vec::new();
    let mut push = |key: &str, value: Option<String>| {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            info.push((key.to_string(), v));
        }
    };
    push("Title", tag(format, "title"));
    push(
        "Container",
        ["format_long_name", "format_name"]
            .iter()
            .find_map(|k| format.get(k)?.as_str())
            .map(str::to_string),
    );
    let duration = number(format, "duration").filter(|d| d.is_finite() && *d >= 0.0);
    push(
        "Duration",
        duration.map(|d| format_duration(d.round() as u64)),
    );
    let size = number(format, "size").map_or(file_size, |s| s as u64);
    push("Size", Some(format_size(size)));
    push(
        "Bitrate",
        number(format, "bit_rate")
            .filter(|b| *b > 0.0)
            .map(|b| format!("{} kb/s", (b / 1000.0).round() as u64)),
    );

    let streams: Vec<&Value> = root
        .get("streams")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let mut kind = "video".to_string();
    let mut seen_video = false;
    for (label, type_name) in [
        ("Video", "video"),
        ("Audio", "audio"),
        ("Subtitle", "subtitle"),
    ] {
        let of_type: Vec<&&Value> = streams
            .iter()
            .filter(|s| s.get("codec_type").and_then(Value::as_str) == Some(type_name))
            .collect();
        for (i, stream) in of_type.iter().take(MAX_STREAMS).enumerate() {
            let value = stream_value(stream, type_name);
            if type_name == "video" && !seen_video {
                seen_video = true;
                kind = format!("video {value}");
                if let Some(d) = duration {
                    kind = format!("{kind}, {}", format_duration(d.round() as u64));
                }
            }
            let key = if of_type.len() > 1 {
                format!("{label} {}", i + 1)
            } else {
                label.to_string()
            };
            push(&key, Some(value));
        }
        if of_type.len() > MAX_STREAMS {
            push(label, Some(format!("{} more", of_type.len() - MAX_STREAMS)));
        }
    }
    if !seen_video {
        kind = "video".to_string();
        if let Some(d) = duration {
            kind = format!("video, {}", format_duration(d.round() as u64));
        }
    }
    Ok(Probe {
        info,
        duration,
        kind,
    })
}

/// Why the loader has no result of a tool.
enum Stop {
    Cancelled,
    /// The text goes to the note of the file.
    Note(String),
}

fn explain(e: ToolError) -> Stop {
    match e {
        ToolError::Cancelled => Stop::Cancelled,
        ToolError::Missing(tool) => Stop::Note(match tool.as_str() {
            "ffprobe" => missing_message("ffprobe", "ffmpeg", "show the video details"),
            "ffmpegthumbnailer" => {
                missing_message("ffmpegthumbnailer", "ffmpegthumbnailer", "show a thumbnail")
            }
            other => missing_message(other, "ffmpeg", "show the video"),
        }),
        ToolError::Timeout(tool) => Stop::Note(format!("{tool} took too long and stopped")),
        ToolError::Failed(text) => Stop::Note(text),
    }
}

fn probe(path: &Path, size: u64, cancel: &AtomicBool) -> Result<Probe, Stop> {
    let mut cmd = Command::new("ffprobe");
    cmd.args(["-v", "error", "-print_format", "json"])
        .args(["-show_format", "-show_streams", "-i"])
        .arg(path);
    let out = run_with_timeout(cmd, PROBE_TIMEOUT, cancel).map_err(explain)?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr);
        return Err(Stop::Note(format!("ffprobe failed: {}", text.trim())));
    }
    parse_probe(&String::from_utf8_lossy(&out.stdout), size)
        .map_err(|e| Stop::Note(format!("ffprobe gave bad data: {e}")))
}

fn read_png(png: &Path) -> Result<ImageDoc, String> {
    let data = std::fs::read(png).map_err(|e| e.to_string())?;
    if data.is_empty() {
        return Err("the tool made no image".into());
    }
    decode_image(&data, Kind::Raster(image::ImageFormat::Png)).map_err(|e| e.to_string())
}

fn thumbnail(path: &Path, duration: Option<f64>, cancel: &AtomicBool) -> Result<ImageDoc, Stop> {
    let dir = tempfile::tempdir()
        .map_err(|e| Stop::Note(format!("cannot write a temporary file: {e}")))?;
    let png = dir.path().join("thumb.png");
    let mut cmd = Command::new("ffmpegthumbnailer");
    cmd.arg("-i")
        .arg(path)
        .arg("-o")
        .arg(&png)
        .args(["-s", &THUMB_SIDE.to_string(), "-t", "10%"]);
    let first = match run_with_timeout(cmd, THUMB_TIMEOUT, cancel) {
        Ok(out) if out.status.success() => read_png(&png).map_err(Stop::Note),
        Ok(out) => Err(Stop::Note(format!(
            "ffmpegthumbnailer failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
        Err(e) => Err(explain(e)),
    };
    let problem = match first {
        Ok(doc) => return Ok(doc),
        Err(Stop::Cancelled) => return Err(Stop::Cancelled),
        Err(Stop::Note(n)) => n,
    };
    // Fall back to ffmpeg. It takes one frame at 10 percent of the time.
    let _ = std::fs::remove_file(&png);
    let seek = duration.map_or(0.0, |d| d * 0.1);
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y", "-ss", &format!("{seek:.3}"), "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf"])
        .arg(format!("scale='min({THUMB_SIDE},iw)':-2"))
        .arg(&png);
    match run_with_timeout(cmd, THUMB_TIMEOUT, cancel) {
        Ok(out) if out.status.success() => read_png(&png).map_err(Stop::Note),
        Ok(_) | Err(ToolError::Missing(_)) => Err(Stop::Note(problem)),
        Err(e) => Err(explain(e)),
    }
}

/// Write the data of a file in an archive to a temporary file.
///
/// Return `None` when the file is longer than `limit` bytes.
pub(super) async fn spill(
    head: &[u8],
    reader: &mut (dyn AsyncRead + Send + Unpin),
    ext: &str,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<Option<tempfile::NamedTempFile>, LoadError> {
    let io = |e: std::io::Error| LoadError::Failed(format!("cannot write a temporary file: {e}"));
    let suffix = if ext.is_empty() {
        String::new()
    } else {
        format!(".{ext}")
    };
    let mut file = tempfile::Builder::new()
        .suffix(&suffix)
        .tempfile()
        .map_err(io)?;
    file.write_all(head).map_err(io)?;
    let mut total = head.len() as u64;
    let mut chunk = vec![0u8; 256 * 1024];
    loop {
        check(cancel)?;
        let n = reader
            .read(&mut chunk)
            .await
            .map_err(|e| LoadError::Failed(e.to_string()))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > limit {
            return Ok(None);
        }
        file.write_all(&chunk[..n]).map_err(io)?;
    }
    file.flush().map_err(io)?;
    Ok(Some(file))
}

/// The message for the user about a video in an archive.
pub const ARCHIVE_PLAY_MESSAGE: &str =
    "Playback of a file in an archive is not available. Copy the file out first.";

/// Start `mpv` for the file. Return at once. `mpv` does not use the
/// standard streams of the viewer. It runs in its own process group.
///
/// A thread waits for the end of `mpv`. Thus no zombie process stays.
pub fn play(path: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let mut child = Command::new("mpv")
        .arg("--")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                missing_message("mpv", "mpv", "play this video")
            } else {
                format!("cannot start mpv: {e}")
            }
        })?;
    let waiter = std::thread::Builder::new()
        .name("mpv".into())
        .spawn(move || {
            let _ = child.wait();
        });
    if let Err(e) = waiter {
        tracing::warn!("cannot start the mpv waiter: {e}");
    }
    Ok(())
}

/// Load a video file. `head` has the first bytes that the loader read.
/// `reader` continues after them.
pub async fn load(
    location: &Location,
    head: Vec<u8>,
    reader: &mut (dyn AsyncRead + Send + Unpin),
    size: u64,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let name = location.path.file_name().unwrap_or_default();
    let mut notes = Vec::new();
    let mut temp = None;
    let (path, play) = if location.is_local() {
        let path = location.path.to_path_buf();
        (Some(path.clone()), Some(path))
    } else {
        temp = spill(
            &head,
            reader,
            &extension_lower(name),
            MAX_VIDEO_TEMP,
            cancel,
        )
        .await?;
        if temp.is_none() {
            notes.push(format!(
                "The video is longer than {}. The viewer shows no details.",
                format_size(MAX_VIDEO_TEMP)
            ));
        }
        (temp.as_ref().map(|t| t.path().to_path_buf()), None)
    };
    check(cancel)?;

    let mut info = Vec::new();
    let mut kind = "video".to_string();
    let mut duration = None;
    let mut thumb = None;
    if let Some(path) = &path {
        match probe(path, size, cancel) {
            Ok(p) => {
                info = p.info;
                kind = p.kind;
                duration = p.duration;
            }
            Err(Stop::Cancelled) => return Err(LoadError::Cancelled),
            Err(Stop::Note(n)) => notes.push(n),
        }
        check(cancel)?;
        match thumbnail(path, duration, cancel) {
            Ok(doc) => thumb = Some(doc),
            Err(Stop::Cancelled) => return Err(LoadError::Cancelled),
            Err(Stop::Note(n)) => notes.push(n),
        }
    }
    drop(temp);
    if info.is_empty() {
        info.push(("Size".into(), format_size(size)));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(LoadError::Cancelled);
    }
    Ok(Loaded {
        kind,
        size: Some(size),
        note: (!notes.is_empty()).then(|| notes.join(" ")),
        bytes: std::sync::Arc::new(head),
        content: Content::Video(VideoDoc { info, thumb, play }),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const SAMPLE: &str = r#"{
  "streams": [
    {"index": 0, "codec_name": "h264", "codec_type": "video", "width": 1920,
     "height": 1080, "r_frame_rate": "30000/1001", "avg_frame_rate": "30000/1001"},
    {"index": 1, "codec_name": "aac", "codec_type": "audio", "sample_rate": "48000",
     "channels": 2, "tags": {"language": "eng"}},
    {"index": 2, "codec_name": "ac3", "codec_type": "audio", "sample_rate": "44100",
     "channels": 1, "tags": {"language": "und"}},
    {"index": 3, "codec_name": "subrip", "codec_type": "subtitle",
     "tags": {"language": "fre", "title": "Forced"}}
  ],
  "format": {"format_name": "matroska,webm", "format_long_name": "Matroska / WebM",
    "duration": "3723.456000", "size": "1048576", "bit_rate": "2252000",
    "tags": {"TITLE": "My Film"}}
}"#;

    fn get<'a>(p: &'a Probe, k: &str) -> Option<&'a str> {
        p.info.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    #[test]
    fn classify_by_extension_and_magic() {
        let n = |s: &str| std::ffi::OsString::from(s);
        assert!(is_video(b"\0\0\0\x20ftypisom", &n("a.MP4")));
        assert!(is_video(b"\0\0\0\x14ftypqt  ", &n("a.mov")));
        assert!(is_video(&[0x1a, 0x45, 0xdf, 0xa3, 0], &n("a.mkv")));
        assert!(is_video(&[0x1a, 0x45, 0xdf, 0xa3, 0], &n("a.webm")));
        assert!(is_video(b"RIFF\0\0\0\0AVI LIST", &n("a.avi")));
        assert!(!is_video(b"RIFF\0\0\0\0WAVEfmt ", &n("a.avi")));
        assert!(is_video(b"FLV\x01\x05", &n("a.flv")));
        assert!(is_video(&[0, 0, 1, 0xba, 0x44], &n("a.mpg")));
        assert!(is_video(b"OggS\0", &n("a.ogv")));
        assert!(!is_video(b"\0\0\0\x20ftypisom", &n("a.txt")));
        assert!(!is_video(b"hello", &n("a.mp4")));
        let mut ts = vec![0u8; 400];
        ts[0] = 0x47;
        ts[188] = 0x47;
        assert!(is_video(&ts, &n("a.ts")));
        assert!(!is_video(b"GET x: number = 1;\n", &n("a.ts")));
        assert!(!is_video(&ts[..100], &n("a.ts")));
    }

    #[test]
    fn parse_probe_sample() {
        let p = parse_probe(SAMPLE, 5).unwrap();
        assert_eq!(get(&p, "Title"), Some("My Film"));
        assert_eq!(get(&p, "Container"), Some("Matroska / WebM"));
        assert_eq!(get(&p, "Duration"), Some("1:02:03"));
        assert_eq!(get(&p, "Size"), Some("1.0 MiB"));
        assert_eq!(get(&p, "Bitrate"), Some("2252 kb/s"));
        assert_eq!(get(&p, "Video"), Some("h264, 1920x1080, 29.97 fps"));
        assert_eq!(get(&p, "Audio 1"), Some("aac, eng, 2 channels, 48000 Hz"));
        assert_eq!(get(&p, "Audio 2"), Some("ac3, 1 channel, 44100 Hz"));
        assert_eq!(get(&p, "Subtitle"), Some("subrip, fre, Forced"));
        assert_eq!(p.kind, "video h264, 1920x1080, 29.97 fps, 1:02:03");
        assert_eq!(p.duration, Some(3723.456));
    }

    #[test]
    fn parse_probe_minimal_and_bad() {
        let p = parse_probe(r#"{"format": {"format_name": "avi"}}"#, 2048).unwrap();
        assert_eq!(get(&p, "Container"), Some("avi"));
        assert_eq!(get(&p, "Size"), Some("2.0 KiB"));
        assert_eq!(get(&p, "Duration"), None);
        assert_eq!(p.kind, "video");
        assert!(parse_probe("{oops", 0).is_err());
        assert!(parse_probe("{}", 0).is_err());
    }

    #[test]
    fn frame_rates() {
        assert_eq!(format_fps("25/1").as_deref(), Some("25 fps"));
        assert_eq!(format_fps("24000/1001").as_deref(), Some("23.98 fps"));
        assert_eq!(format_fps("0/0"), None);
        assert_eq!(format_fps("x"), None);
    }

    #[test]
    fn play_message_for_missing_mpv() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.mp4");
        if Command::new("mpv").arg("--version").output().is_ok() {
            eprintln!("skipped: mpv is installed");
            return;
        }
        assert_eq!(
            play(&p).unwrap_err(),
            "mpv is not installed. Install mpv to play this video"
        );
    }

    #[test]
    fn duration_text() {
        assert_eq!(format_duration(59), "0:59");
        assert_eq!(format_duration(3723), "1:02:03");
    }

    #[test]
    fn missing_tool_notes() {
        let Stop::Note(n) = explain(ToolError::Missing("ffprobe".into())) else {
            panic!("no note");
        };
        assert_eq!(
            n,
            "ffprobe is not installed. Install ffmpeg to show the video details"
        );
        let Stop::Note(n) = explain(ToolError::Missing("ffmpegthumbnailer".into())) else {
            panic!("no note");
        };
        assert!(n.starts_with("ffmpegthumbnailer is not installed."), "{n}");
        assert!(matches!(explain(ToolError::Cancelled), Stop::Cancelled));
    }

    fn have(tool: &str) -> bool {
        Command::new(tool).arg("-version").output().is_ok()
    }

    /// Make a video of one second with `ffmpeg`. Return `None` when the
    /// tool is missing or fails.
    fn make_video(dir: &Path) -> Option<PathBuf> {
        let p = dir.join("a.mp4");
        let ok = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=160x120:rate=10:duration=1")
            .args(["-pix_fmt", "yuv420p"])
            .arg(&p)
            .status()
            .ok()?
            .success();
        ok.then_some(p)
    }

    #[test]
    fn probe_and_thumbnail_of_a_real_file() {
        if !have("ffprobe") || !have("ffmpeg") {
            eprintln!("skipped: ffprobe or ffmpeg is not installed");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let Some(p) = make_video(dir.path()) else {
            eprintln!("skipped: ffmpeg cannot make a video");
            return;
        };
        let cancel = AtomicBool::new(false);
        let probe = probe(&p, 0, &cancel).ok().unwrap();
        assert_eq!(get(&probe, "Video"), Some("h264, 160x120, 10 fps"));
        assert!(probe.kind.starts_with("video h264"), "{}", probe.kind);
        let doc = thumbnail(&p, probe.duration, &cancel).ok().unwrap();
        assert_eq!(doc.width * 3, doc.height * 4);
    }

    #[test]
    fn load_a_local_video() {
        if !have("ffprobe") || !have("ffmpeg") {
            eprintln!("skipped: ffprobe or ffmpeg is not installed");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let Some(p) = make_video(dir.path()) else {
            eprintln!("skipped: ffmpeg cannot make a video");
            return;
        };
        let loc = Location::local(&p);
        let l = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(super::super::load(
                &loc,
                super::super::Options {
                    dark: true,
                    ..Default::default()
                },
                &AtomicBool::new(false),
            ))
            .unwrap();
        assert!(l.kind.starts_with("video h264"), "{}", l.kind);
        let Content::Video(doc) = l.content else {
            panic!("not a video");
        };
        assert_eq!(doc.play.as_deref(), Some(p.as_path()));
        assert!(doc.info.iter().any(|(k, _)| k == "Container"));
    }
}
