//! Previewers from the config.
//!
//! A previewer is a command that the user sets for a file pattern in a
//! section `[[preview]]` of the config. The command runs without a
//! shell and with a time limit. Its output is a text or an image.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use tuifile_core::config::{Config, Preview, PreviewOutput, config_dir};
use tuifile_core::location::Location;

use super::images::decode_image;
use super::text::{TextDoc, decode_text};
use super::tool::{MAX_OUTPUT, ToolError, missing_message, run_with_timeout};
use super::video::spill;
use super::{Content, Kind, LoadError, Loaded, MAX_HEX, check, extension_lower, format_size};

/// The maximum size of a file in an archive that the viewer writes to a
/// temporary file for a previewer.
pub const MAX_PREVIEW_TEMP: u64 = 512 * 1024 * 1024;

/// Read the config file. A missing file or a file with an error gives
/// the default config. This function blocks.
pub fn configured() -> Config {
    let Some(dir) = config_dir() else {
        return Config::default();
    };
    let (config, error) = Config::load(&dir.join("config.toml"));
    if let Some(e) = error {
        tracing::warn!("config error: {e}");
    }
    config
}

/// Remove the ANSI escape sequences from a text. The function removes
/// CSI sequences (colors and cursor moves), OSC sequences (for example
/// links) and other two-character sequences.
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        if chars.peek() == Some(&'\\') {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            Some(c) if ('\u{20}'..='\u{2f}').contains(&c) => {
                // The sequence has intermediate bytes and a final byte.
                while chars
                    .next_if(|c| ('\u{20}'..='\u{2f}').contains(c))
                    .is_some()
                {}
                chars.next();
            }
            _ => {}
        }
    }
    out
}

fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = strip_ansi(&text);
    line.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .trim()
        .chars()
        .take(200)
        .collect()
}

fn image_kind(bytes: &[u8]) -> Kind {
    match image::guess_format(bytes) {
        Ok(format) => Kind::Raster(format),
        Err(_) => Kind::Svg,
    }
}

/// Read the first bytes of the file for the hex view. The hex view
/// shows the file, not the output of the previewer.
fn read_head(path: &Path) -> Result<Vec<u8>, LoadError> {
    use std::io::Read;
    let file = std::fs::File::open(path)
        .map_err(|e| LoadError::Failed(format!("{}: {e}", path.display())))?;
    let mut head = Vec::new();
    file.take(MAX_HEX as u64)
        .read_to_end(&mut head)
        .map_err(|e| LoadError::Failed(format!("{}: {e}", path.display())))?;
    Ok(head)
}

/// Run a previewer for a file and make the content from its output.
///
/// A file in an archive goes to a temporary file first. The error text
/// of `LoadError::Failed` names the command and the problem.
pub async fn load(
    location: &Location,
    previewer: &Preview,
    size: u64,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let command = previewer.command.as_str();
    let failed = |why: String| LoadError::Failed(format!("The previewer \"{command}\" {why}"));
    let mut temp = None;
    let path: PathBuf = if location.is_local() {
        location.path.to_path_buf()
    } else {
        let name = location.path.file_name().unwrap_or_default();
        let mut reader = location.vfs.open_read(&location.path).await?;
        temp = spill(
            &[],
            &mut reader,
            &extension_lower(name),
            MAX_PREVIEW_TEMP,
            cancel,
        )
        .await?;
        match &temp {
            Some(t) => t.path().to_path_buf(),
            None => {
                return Err(failed(format!(
                    "did not run. The file is longer than {}.",
                    format_size(MAX_PREVIEW_TEMP)
                )));
            }
        }
    };
    check(cancel)?;
    let argv: Vec<OsString> = previewer
        .argv(&path)
        .map_err(|e| failed(format!("has an error: {e}.")))?;
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    let head = read_head(&path)?;
    let limit = previewer.timeout_limit();
    let result = run_with_timeout(cmd, limit, cancel);
    drop(temp);
    let out = match result {
        Ok(out) => out,
        Err(ToolError::Cancelled) => return Err(LoadError::Cancelled),
        Err(ToolError::Missing(tool)) => {
            return Err(failed(format!(
                "cannot run. {}.",
                missing_message(&tool, &tool, "use this previewer")
            )));
        }
        Err(ToolError::Timeout(_)) => {
            return Err(failed(format!(
                "did not end in {} s. The viewer stopped it.",
                limit.as_secs()
            )));
        }
        Err(ToolError::Failed(e)) => return Err(failed(format!("failed: {e}."))),
    };
    if !out.status.success() {
        let detail = first_line(&out.stderr);
        let sep = if detail.is_empty() { "" } else { ": " };
        return Err(failed(format!("failed with {}{sep}{detail}", out.status)));
    }
    check(cancel)?;
    let cut = out.stdout.len() as u64 >= MAX_OUTPUT;
    let mut note = cut.then(|| {
        format!(
            "The output of the previewer is longer than {}.",
            format_size(MAX_OUTPUT)
        )
    });
    let stdout = out.stdout;
    let (content, kind) = match previewer.output {
        PreviewOutput::Text => {
            let (text, encoding) = decode_text(&stdout);
            let doc = TextDoc::new(strip_ansi(&text));
            (
                Content::Text(doc),
                format!("preview, {encoding}: {command}"),
            )
        }
        PreviewOutput::Image => match decode_image(&stdout, image_kind(&stdout)) {
            Ok(doc) => {
                let kind = format!("preview image {}x{}: {command}", doc.width, doc.height);
                (Content::Image(doc), kind)
            }
            Err(e) => {
                return Err(failed(format!("did not give a valid image: {e}.")));
            }
        },
    };
    if let (Content::Text(_), true) = (&content, cut) {
        note = note.map(|n| format!("{n} The viewer shows the first part."));
    }
    Ok(Loaded {
        kind,
        size: Some(size),
        note,
        bytes: Arc::new(head),
        content,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::load::{Options, load as load_any};
    use std::io::Cursor;

    fn preview(pattern: &str, command: &str, output: PreviewOutput, timeout: u64) -> Preview {
        Preview {
            pattern: pattern.into(),
            command: command.into(),
            output,
            timeout: Some(timeout),
        }
    }

    fn run(path: &std::path::Path, previewers: Vec<Preview>) -> Result<Loaded, LoadError> {
        let options = Options {
            dark: true,
            previewers,
            encoding: None,
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(load_any(
                &Location::local(path),
                options,
                &AtomicBool::new(false),
            ))
    }

    fn png_bytes() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(3, 2, image::Rgba([0, 255, 0, 255]));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn text_of(l: &Loaded) -> String {
        match &l.content {
            Content::Text(d) => d.text().into_owned(),
            other => panic!("not text: {other:?}"),
        }
    }

    #[test]
    fn ansi_is_stripped() {
        assert_eq!(strip_ansi("\u{1b}[1;31mred\u{1b}[0m plain"), "red plain");
        assert_eq!(strip_ansi("a\u{1b}[2Kb\u{1b}[10;5Hc"), "abc");
        assert_eq!(
            strip_ansi("\u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{1b}\\ end"),
            "link end"
        );
        assert_eq!(strip_ansi("a\u{1b}(Bb\u{1b}"), "ab");
        assert_eq!(strip_ansi("ünï\ncode"), "ünï\ncode");
        assert_eq!(strip_ansi("trunc\u{1b}[31"), "trunc");
    }

    #[test]
    fn previewer_wins_over_builtin() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a b'c.txt");
        std::fs::write(&p, "hello\n").unwrap();
        let none = run(&p, Vec::new()).unwrap();
        assert!(none.kind.starts_with("text"), "{}", none.kind);
        let l = run(
            &p,
            vec![preview(
                "*.txt",
                "sed s/hello/HI/ %f",
                PreviewOutput::Text,
                10,
            )],
        )
        .unwrap();
        assert!(l.kind.starts_with("preview, UTF-8: sed"), "{}", l.kind);
        assert_eq!(text_of(&l), "HI\n");
        assert!(l.note.is_none());
        // The first match wins. A later match does not run.
        let l = run(
            &p,
            vec![
                preview("*.md", "false", PreviewOutput::Text, 10),
                preview("*.txt", "cat", PreviewOutput::Text, 10),
                preview("*", "false", PreviewOutput::Text, 10),
            ],
        )
        .unwrap();
        assert_eq!(text_of(&l), "hello\n");
    }

    #[test]
    fn hex_shows_the_file_and_not_the_output() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "hello\n").unwrap();
        let l = run(
            &p,
            vec![preview(
                "*.txt",
                "sed s/hello/HELLO/",
                PreviewOutput::Text,
                10,
            )],
        )
        .unwrap();
        assert_eq!(text_of(&l), "HELLO\n");
        assert_eq!(l.bytes.as_slice(), b"hello\n");
        let q = dir.path().join("a.raw");
        std::fs::write(&q, png_bytes()).unwrap();
        let l = run(&q, vec![preview("*.raw", "cat", PreviewOutput::Image, 10)]).unwrap();
        assert_eq!(l.bytes.as_slice(), png_bytes().as_slice());
    }

    #[test]
    fn text_output_is_stripped_of_ansi() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.col");
        std::fs::write(&p, "\u{1b}[32mgreen\u{1b}[0m\n").unwrap();
        let l = run(&p, vec![preview("*.col", "cat", PreviewOutput::Text, 10)]).unwrap();
        assert_eq!(text_of(&l), "green\n");
    }

    #[test]
    fn image_output_is_decoded() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.raw");
        std::fs::write(&p, png_bytes()).unwrap();
        let l = run(
            &p,
            vec![preview("*.raw", "cat %f", PreviewOutput::Image, 10)],
        )
        .unwrap();
        let Content::Image(doc) = &l.content else {
            panic!("not an image");
        };
        assert_eq!((doc.width, doc.height), (3, 2));
        assert!(l.kind.starts_with("preview image 3x2: cat"), "{}", l.kind);
        // Output that is not an image gives the built-in preview and a note.
        let q = dir.path().join("b.raw");
        std::fs::write(&q, "text").unwrap();
        let l = run(&q, vec![preview("*.raw", "cat", PreviewOutput::Image, 10)]).unwrap();
        assert!(l.kind.starts_with("text"), "{}", l.kind);
        assert!(l.note.unwrap().contains("did not give a valid image"));
    }

    #[test]
    fn timeout_gives_fallback_with_note() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "body\n").unwrap();
        let start = std::time::Instant::now();
        let l = run(
            &p,
            vec![preview(
                "*.txt",
                "sh -c 'sleep 30' x %f",
                PreviewOutput::Text,
                1,
            )],
        )
        .unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        assert!(l.kind.starts_with("text"), "{}", l.kind);
        assert_eq!(text_of(&l), "body\n");
        let note = l.note.unwrap();
        assert!(note.contains("sleep 30"), "{note}");
        assert!(note.contains("did not end in 1 s"), "{note}");
    }

    #[test]
    fn missing_tool_and_bad_exit_give_notes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "body\n").unwrap();
        let l = run(
            &p,
            vec![preview(
                "*.txt",
                "no-such-previewer-xyz",
                PreviewOutput::Text,
                5,
            )],
        )
        .unwrap();
        let note = l.note.unwrap();
        assert!(note.contains("no-such-previewer-xyz"), "{note}");
        assert!(note.contains("not installed"), "{note}");
        let l = run(
            &p,
            vec![preview(
                "*.txt",
                "sh -c 'echo oops >&2; exit 3' x",
                PreviewOutput::Text,
                5,
            )],
        )
        .unwrap();
        let note = l.note.clone().unwrap();
        assert!(
            note.contains("failed with") && note.contains("oops"),
            "{note}"
        );
        assert_eq!(text_of(&l), "body\n");
    }

    #[test]
    fn file_in_archive_goes_to_temp_file() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("a.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        w.start_file("in side.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"from zip\n").unwrap();
        w.finish().unwrap();
        let vfs = Arc::new(tuifile_core::archive::ArchiveVfs::new(Location::local(
            &zip_path,
        )));
        let loc = Location::new(vfs, "/in side.txt");
        let options = Options {
            dark: true,
            previewers: vec![preview(
                "*.txt",
                "sh -c 'tr a-z A-Z < \"$1\"' x %f",
                PreviewOutput::Text,
                10,
            )],
            encoding: None,
        };
        let l = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(load_any(&loc, options, &AtomicBool::new(false)))
            .unwrap();
        assert_eq!(text_of(&l), "FROM ZIP\n");
    }
}
