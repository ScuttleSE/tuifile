//! Load a file or a directory for the viewer.
//!
//! The code in this module does not need a window. The loader runs in a
//! background thread. It checks a cancel flag between its stages.

pub mod audio;
pub mod font;
mod hex;
mod images;
mod list;
pub mod pdf;
pub mod preview;
#[cfg(test)]
mod robust;
mod text;
pub mod tool;
pub mod video;

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::io::{AsyncRead, AsyncReadExt};
use tuifile_core::archive;
use tuifile_core::location::Location;
use tuifile_core::vfs::VfsError;

pub use audio::AudioDoc;
pub use hex::hex_row;
pub use images::{ImageDoc, decode_image};
pub use list::ListRow;
pub use text::{LineSource, Span, TextDoc};
pub use video::VideoDoc;

use hex::hex_loaded;

/// A local text file larger than this is a memory map with a line
/// index. It has no colors and no wrap.
pub const LARGE_TEXT: u64 = 16 * 1024 * 1024;
/// The maximum number of bytes of a text file that the viewer reads.
pub const MAX_TEXT: usize = 64 * 1024 * 1024;
/// The maximum number of bytes that the hex view shows.
pub const MAX_HEX: usize = 16 * 1024 * 1024;
/// The maximum number of bytes of an image file that the viewer reads.
pub const MAX_IMAGE: usize = 256 * 1024 * 1024;
/// The maximum size of a JSON file that the viewer formats.
pub const MAX_JSON: usize = 8 * 1024 * 1024;
/// The maximum number of entries that the viewer shows for an archive.
pub const MAX_ARCHIVE_ENTRIES: usize = 10_000;
/// The maximum number of names that the viewer shows for a directory.
pub const MAX_DIR_NAMES: usize = 1000;
/// The number of bytes that decide if a file is text.
const HEAD: usize = 8192;

/// The reason why a load did not give a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// A newer load replaced this load.
    Cancelled,
    /// The load failed. The text tells why.
    Failed(String),
}

impl From<VfsError> for LoadError {
    fn from(e: VfsError) -> Self {
        LoadError::Failed(e.to_string())
    }
}

/// The options of a load.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// True when the background is dark. This selects the syntax theme.
    pub dark: bool,
    /// The previewers of the config. They have priority over the
    /// built-in previews.
    pub previewers: Vec<tuifile_core::config::Preview>,
}

/// The content that the viewer shows.
#[derive(Debug)]
pub enum Content {
    /// A text with line numbers.
    Text(TextDoc),
    /// A Markdown text. The viewer shows it rendered. The source text
    /// is available through the source view.
    Markdown(TextDoc),
    /// A hex dump of the bytes.
    Hex,
    /// An image.
    Image(ImageDoc),
    /// The tags and the cover of an audio file.
    Audio(AudioDoc),
    /// The metadata and the thumbnail of a video file.
    Video(VideoDoc),
    /// A list of names, for a directory or an archive.
    List {
        /// The lines above the list.
        header: Vec<String>,
        /// The rows.
        rows: Vec<ListRow>,
    },
}

/// The result of a load.
#[derive(Debug)]
pub struct Loaded {
    /// The type of the file as text, for example `text, UTF-8, Rust`.
    pub kind: String,
    /// The size in bytes, when it is known.
    pub size: Option<u64>,
    /// A note, for example that the file is longer than the viewer reads.
    pub note: Option<String>,
    /// The first bytes of the file for the hex view.
    pub bytes: Arc<Vec<u8>>,
    /// The content.
    pub content: Content,
}

/// The kind of a file by its first bytes and its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A raster image with a format that the `image` crate knows.
    Raster(image::ImageFormat),
    /// An SVG image.
    Svg,
    /// A PDF file.
    Pdf,
    /// An audio file.
    Audio,
    /// A video file.
    Video,
    /// A TrueType or OpenType font.
    Font,
    /// Text.
    Text,
    /// Other data.
    Binary,
}

fn extension_lower(name: &OsStr) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Return true when the name has a Markdown extension.
pub fn is_markdown(name: &OsStr) -> bool {
    matches!(extension_lower(name).as_str(), "md" | "markdown")
}

/// Find the kind of a file from its first bytes and its name.
pub fn classify(head: &[u8], name: &OsStr) -> Kind {
    if let Ok(format) = image::guess_format(head) {
        return Kind::Raster(format);
    }
    if pdf::has_magic(head) && extension_lower(name) == "pdf" {
        return Kind::Pdf;
    }
    if audio::is_audio(head, name) {
        return Kind::Audio;
    }
    if video::is_video(head, name) {
        return Kind::Video;
    }
    if font::has_magic(head, name) {
        return Kind::Font;
    }
    if extension_lower(name) == "svg" {
        return Kind::Svg;
    }
    if is_text(head) {
        Kind::Text
    } else {
        Kind::Binary
    }
}

/// Return true when the bytes look like text.
///
/// A byte order mark of UTF-16 means text. A NUL byte in the first 8 KiB
/// means data.
pub fn is_text(head: &[u8]) -> bool {
    if head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]) {
        return true;
    }
    !head.iter().take(HEAD).any(|&b| b == 0)
}

/// Make a size as text, for example `1.5 MiB`.
pub fn format_size(size: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if size < 1024 {
        return format!("{size} B");
    }
    let mut v = size as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    format!("{v:.1} {}", UNITS[unit])
}

/// Run a call into a library. A panic of the library gives an error text.
///
/// A parser can panic on a bad file. The viewer must show a fallback
/// and must not stop.
pub(crate) fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let text = p
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        tracing::error!("a library panicked: {text}");
        Err("the file has an error that stopped the reader".to_string())
    })
}

fn guard_load_font(
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(ImageDoc, font::FontInfo), LoadError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        font::render_sample(bytes, cancel)
    }))
    .unwrap_or_else(|_| {
        Err(LoadError::Failed(
            "the file has an error that stopped the reader".to_string(),
        ))
    })
}

/// Run a whole load. A panic gives a `Failed` result.
///
/// The loader thread must always send a result. Without a result, the
/// viewer shows the loading state for ever.
pub fn guard_load(f: impl FnOnce() -> Result<Loaded, LoadError>) -> Result<Loaded, LoadError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(LoadError::Failed(
            "the file has an error that stopped the viewer".to_string(),
        ))
    })
}

fn check(cancel: &AtomicBool) -> Result<(), LoadError> {
    if cancel.load(Ordering::Relaxed) {
        Err(LoadError::Cancelled)
    } else {
        Ok(())
    }
}

/// Read into `buf` until it has more than `limit` bytes or the data
/// ends. Return true when `buf` has more than `limit` bytes. The caller
/// must remove the bytes after the limit.
async fn read_more(
    reader: &mut (dyn AsyncRead + Send + Unpin),
    buf: &mut Vec<u8>,
    limit: usize,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<bool, LoadError> {
    let mut chunk = vec![0u8; 256 * 1024];
    while buf.len() <= limit {
        check(cancel)?;
        let want = chunk.len().min(limit + 1 - buf.len());
        let n = reader
            .read(&mut chunk[..want])
            .await
            .map_err(|e| VfsError::from_io(path, e))?;
        if n == 0 {
            return Ok(false);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    // Keep the bytes after the limit. A next call continues after them.
    Ok(true)
}

/// Load a location. A directory gives a list. A file gives its content.
///
/// A previewer of the config that matches the name goes first. When it
/// fails, the built-in preview shows the file and a note tells why.
pub async fn load(
    location: &Location,
    options: Options,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let meta = location.vfs.metadata(&location.path).await?;
    check(cancel)?;
    if meta.is_dir_like() {
        return list::load_dir(location, cancel).await;
    }
    let size = meta.size();
    let name = location.path.file_name().unwrap_or_default();
    let mut problem = None;
    if let Some(p) = options.previewers.iter().find(|p| p.matches(name)) {
        match preview::load(location, p, size, cancel).await {
            Ok(loaded) => return Ok(loaded),
            Err(LoadError::Cancelled) => return Err(LoadError::Cancelled),
            Err(LoadError::Failed(e)) => {
                tracing::info!("previewer failed: {e}");
                problem = Some(e);
            }
        }
    }
    let mut loaded = load_file(location, &options, size, cancel).await?;
    if let Some(p) = problem {
        loaded.note = Some(match loaded.note {
            Some(n) => format!("{p} {n}"),
            None => p,
        });
    }
    Ok(loaded)
}

async fn load_file(
    location: &Location,
    options: &Options,
    size: u64,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let vfs = &location.vfs;
    let path = &location.path;
    let name = path.file_name().unwrap_or_default();

    let archive_format = if location.is_local() {
        archive::detect(path).ok().flatten()
    } else {
        archive::format_from_name(name)
    };
    if let Some(format) = archive_format {
        return list::load_archive(location, format.name(), size, cancel).await;
    }

    let mut reader = vfs.open_read(path).await?;
    let mut bytes = Vec::new();
    let more = read_more(&mut reader, &mut bytes, HEAD, path, cancel).await?;
    let kind = classify(&bytes, name);
    if kind == Kind::Video {
        check(cancel)?;
        return video::load(location, bytes, &mut reader, size, cancel).await;
    }
    if kind == Kind::Text
        && location.is_local()
        && size > LARGE_TEXT
        && !is_markdown(name)
        && text::Structured::from_extension(&extension_lower(name)).is_none()
        && let Some(loaded) = text::load_mapped(path, &bytes, size, None, cancel)?
    {
        return Ok(loaded);
    }
    let limit = match kind {
        Kind::Raster(_) | Kind::Svg => MAX_IMAGE,
        Kind::Pdf => pdf::MAX_PDF,
        Kind::Audio => audio::MAX_AUDIO,
        Kind::Video => 0,
        Kind::Font => font::MAX_FONT,
        Kind::Text => MAX_TEXT,
        Kind::Binary => MAX_HEX,
    };
    let mut truncated = false;
    if more {
        truncated = read_more(&mut reader, &mut bytes, limit, path, cancel).await?;
        bytes.truncate(limit);
    }
    check(cancel)?;
    let mut note = None;
    if truncated {
        let what = if kind == Kind::Binary {
            "hex view"
        } else {
            "viewer"
        };
        note = Some(format!(
            "The file is longer. The {what} shows the first {}.",
            format_size(limit as u64)
        ));
    }

    match kind {
        Kind::Raster(_) | Kind::Svg if !truncated => {
            match guarded(|| decode_image(&bytes, kind)) {
                Ok(doc) => {
                    let label = match kind {
                        Kind::Raster(f) => format!("{f:?}").to_lowercase(),
                        _ => "svg".to_string(),
                    };
                    let kind = format!("image {}x{} {label}", doc.width, doc.height);
                    bytes.truncate(MAX_HEX);
                    return Ok(Loaded {
                        kind,
                        size: Some(size),
                        note,
                        bytes: Arc::new(bytes),
                        content: Content::Image(doc),
                    });
                }
                Err(e) => {
                    tracing::warn!("cannot decode image: {e}");
                    note = Some(format!("The image has an error: {e}"));
                }
            }
            hex_loaded(bytes, size, note, "hex")
        }
        Kind::Pdf if !truncated => {
            let bytes = Arc::new(bytes);
            match pdf::open(Arc::clone(&bytes), cancel) {
                Ok(doc) => {
                    let kind = format!("PDF, {} pages", doc.pdf.as_ref().map_or(0, |p| p.pages));
                    let mut hex = bytes.as_ref().clone();
                    hex.truncate(MAX_HEX);
                    return Ok(Loaded {
                        kind,
                        size: Some(size),
                        note,
                        bytes: Arc::new(hex),
                        content: Content::Image(doc),
                    });
                }
                Err(LoadError::Cancelled) => return Err(LoadError::Cancelled),
                Err(LoadError::Failed(e)) => {
                    tracing::warn!("cannot show PDF: {e}");
                    note = Some(e);
                }
            }
            let mut bytes = bytes.as_ref().clone();
            bytes.truncate(MAX_HEX);
            hex_loaded(bytes, size, note, "hex")
        }
        Kind::Audio if !truncated => match guarded(|| audio::read(&bytes)) {
            Ok(doc) => {
                let kind = audio::kind_text(&doc);
                bytes.truncate(MAX_HEX);
                Ok(Loaded {
                    kind,
                    size: Some(size),
                    note,
                    bytes: Arc::new(bytes),
                    content: Content::Audio(doc),
                })
            }
            Err(e) => {
                tracing::warn!("cannot read audio: {e}");
                hex_loaded(
                    bytes,
                    size,
                    Some(format!("The audio file has an error: {e}")),
                    "hex",
                )
            }
        },
        Kind::Font if !truncated => match guard_load_font(&bytes, cancel) {
            Ok((doc, info)) => {
                let kind = format!("font {}", info.format);
                bytes.truncate(MAX_HEX);
                Ok(Loaded {
                    kind,
                    size: Some(size),
                    note: Some(info.summary()),
                    bytes: Arc::new(bytes),
                    content: Content::Image(doc),
                })
            }
            Err(LoadError::Cancelled) => Err(LoadError::Cancelled),
            Err(LoadError::Failed(e)) => {
                tracing::warn!("cannot show font: {e}");
                hex_loaded(
                    bytes,
                    size,
                    Some(format!("The font has an error: {e}")),
                    "hex",
                )
            }
        },
        Kind::Text => {
            let mut loaded = text::load_text(bytes, name, size, truncated, note, options, cancel)?;
            if is_markdown(name)
                && let Content::Text(doc) = std::mem::replace(&mut loaded.content, Content::Hex)
            {
                loaded.content = Content::Markdown(doc);
            }
            Ok(loaded)
        }
        _ => hex_loaded(bytes, size, note, "hex"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::images::MAX_SIDE;
    use super::text::{Structured, decode_text, format_structured};
    use super::*;
    use std::io::{Cursor, Write};

    const OPTIONS: Options = Options {
        dark: true,
        previewers: Vec::new(),
    };

    fn run(location: &Location) -> Result<Loaded, LoadError> {
        let cancel = AtomicBool::new(false);
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(load(location, OPTIONS, &cancel))
    }

    fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([255, 0, 0, 255]));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn classify_kinds() {
        let png = png_bytes(2, 2);
        assert_eq!(
            classify(&png, OsStr::new("a.png")),
            Kind::Raster(image::ImageFormat::Png)
        );
        assert_eq!(classify(b"%PDF-1.4\n", OsStr::new("a.PDF")), Kind::Pdf);
        assert_eq!(classify(b"%PDF-1.4\n", OsStr::new("a.txt")), Kind::Text);
        assert_eq!(classify(b"hello", OsStr::new("a.pdf")), Kind::Text);
        assert_eq!(classify(b"<svg></svg>", OsStr::new("a.SVG")), Kind::Svg);
        assert_eq!(classify(b"hello\n", OsStr::new("a.txt")), Kind::Text);
        assert_eq!(classify(&[1, 2, 0, 3], OsStr::new("a.bin")), Kind::Binary);
        assert_eq!(classify(b"", OsStr::new("empty")), Kind::Text);
        assert!(is_text(&[0xff, 0xfe, b'a', 0]));
    }

    #[test]
    fn load_pdf_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.pdf");
        std::fs::write(&p, pdf::tests::tiny_pdf(2)).unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert_eq!(l.kind, "PDF, 2 pages");
        let Content::Image(doc) = l.content else {
            panic!("not an image");
        };
        assert_eq!(doc.pdf.as_ref().map(|p| p.pages), Some(2));
    }

    #[test]
    fn load_audio_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        std::fs::write(&p, audio::tests::tagged_wav(&[])).unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert_eq!(l.kind, "audio WAV, 0:01");
        let Content::Audio(doc) = l.content else {
            panic!("not audio");
        };
        assert_eq!(doc.info[0], ("Title".to_string(), "Song".to_string()));
        let q = dir.path().join("b.wav");
        std::fs::write(&q, b"RIFF\0\0\0\0WAVEjunk").unwrap();
        let l = run(&Location::local(&q)).unwrap();
        assert_eq!(l.kind, "hex");
        assert!(l.note.unwrap().contains("audio file has an error"));
    }

    #[test]
    fn load_font_file() {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let Some(data) = db
            .faces()
            .find(|f| f.index == 0)
            .and_then(|f| db.with_face_data(f.id, |d, _| d.to_vec()))
        else {
            eprintln!("skipped: no font found");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let ext = if data.starts_with(b"OTTO") {
            "otf"
        } else {
            "ttf"
        };
        if !font::has_magic(&data, OsStr::new(&format!("a.{ext}"))) {
            eprintln!("skipped: the font has an unusual format");
            return;
        }
        let p = dir.path().join(format!("a.{ext}"));
        std::fs::write(&p, &data).unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert!(l.kind.starts_with("font "), "{}", l.kind);
        assert!(l.note.unwrap().contains("glyphs"));
        let Content::Image(doc) = l.content else {
            panic!("not an image");
        };
        assert!(doc.mask);
    }

    #[test]
    fn markdown_names() {
        assert!(is_markdown(OsStr::new("README.md")));
        assert!(is_markdown(OsStr::new("a.MARKDOWN")));
        assert!(!is_markdown(OsStr::new("a.txt")));
        assert!(!is_markdown(OsStr::new("md")));
    }

    #[test]
    fn load_markdown_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.md");
        std::fs::write(&p, "# Title\n\nSome *text*.\n").unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert!(l.kind.starts_with("text, UTF-8"), "{}", l.kind);
        let Content::Markdown(doc) = l.content else {
            panic!("not markdown");
        };
        assert_eq!(doc.len(), 3);
        assert_eq!(doc.line(0), "# Title");
    }

    #[test]
    fn decode_utf8_and_latin1() {
        let (t, e) = decode_text("héllo".as_bytes());
        assert_eq!((t.as_str(), e.as_str()), ("héllo", "UTF-8"));
        let latin1 = b"caf\xe9 au lait, cr\xe8me br\xfbl\xe9e";
        let (t, e) = decode_text(latin1);
        assert!(t.contains("café"), "{t}");
        assert_ne!(e, "UTF-8");
        let (t, _) = decode_text(&[b'a', 0xe2, 0x82]);
        assert_eq!(t, "a");
        let (t, e) = decode_text(&[0xff, 0xfe, b'h', 0, b'i', 0]);
        assert_eq!((t.as_str(), e.as_str()), ("hi", "UTF-16LE"));
    }

    #[test]
    fn hex_row_format() {
        let row = hex_row(16, b"Hello, world!\x00\x01\x02");
        assert_eq!(
            row,
            "00000010  48 65 6c 6c 6f 2c 20 77  6f 72 6c 64 21 00 01 02  |Hello, world!...|"
        );
        let short = hex_row(0, b"ab");
        assert!(short.starts_with("00000000  61 62    "));
        assert!(short.ends_with("|ab|"));
        assert_eq!(short.len(), row.len() - 14);
    }

    #[test]
    fn structured_extensions() {
        assert_eq!(Structured::from_extension("json"), Some(Structured::Json));
        assert_eq!(Structured::from_extension("toml"), Some(Structured::Toml));
        assert_eq!(Structured::from_extension("yaml"), Some(Structured::Yaml));
        assert_eq!(Structured::from_extension("yml"), Some(Structured::Yaml));
        assert_eq!(Structured::from_extension("txt"), None);
    }

    #[test]
    fn json_pretty_print_keeps_order() {
        let p = Structured::Json.format(r#"{"b":1,"a":[1,2]}"#).unwrap();
        assert!(p.starts_with("{\n  \"b\": 1,"), "{p}");
        assert!(p.find("\"b\"") < p.find("\"a\""));
        assert!(Structured::Json.format("{oops").is_err());
    }

    #[test]
    fn toml_pretty_print_keeps_order() {
        let p = Structured::Toml
            .format("z = 1\na = 2\n[t]\nk = \"v\"\n")
            .unwrap();
        assert!(p.find("z = 1") < p.find("a = 2"), "{p}");
        assert!(p.contains("[t]"), "{p}");
        assert!(Structured::Toml.format("a = ").is_err());
    }

    #[test]
    fn yaml_pretty_print_keeps_order() {
        let p = Structured::Yaml.format("z:   1\na: [1,   2]\n").unwrap();
        assert!(p.find("z: 1") < p.find("a:"), "{p}");
        assert!(Structured::Yaml.format("a: [1,").is_err());
    }

    #[test]
    fn format_has_a_size_limit() {
        let small = format_structured(Structured::Json, "{\"a\":1}");
        assert!(matches!(small, Some(Ok(_))));
        let big = format!("[{}0]", "0,".repeat(MAX_JSON / 2));
        assert!(big.len() >= MAX_JSON);
        assert!(format_structured(Structured::Json, &big).is_none());
    }

    #[test]
    fn load_formats_json_and_yaml() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.json");
        std::fs::write(&p, r#"{"b":1,"a":2}"#).unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert!(l.kind.contains("JSON (formatted)"), "{}", l.kind);
        assert!(l.note.is_none());
        let Content::Text(doc) = l.content else {
            panic!("not text");
        };
        assert_eq!(doc.len(), 4);
        let y = dir.path().join("a.yml");
        std::fs::write(&y, "a:   1\n").unwrap();
        let l = run(&Location::local(&y)).unwrap();
        assert!(l.kind.contains("YAML (formatted)"), "{}", l.kind);
    }

    #[test]
    fn parse_error_shows_original_with_note() {
        let dir = tempfile::tempdir().unwrap();
        for (name, src, label) in [
            ("a.json", "{oops", "JSON"),
            ("a.toml", "a = ", "TOML"),
            ("a.yaml", "a: [1,", "YAML"),
        ] {
            let p = dir.path().join(name);
            std::fs::write(&p, src).unwrap();
            let l = run(&Location::local(&p)).unwrap();
            assert!(!l.kind.contains("formatted"), "{}", l.kind);
            let note = l.note.unwrap();
            assert!(note.starts_with(&format!("Not valid {label}: ")), "{note}");
            let Content::Text(doc) = l.content else {
                panic!("not text");
            };
            assert_eq!(doc.text(), src);
        }
    }

    #[test]
    fn text_lines() {
        let doc = TextDoc::new("a\r\nbb\n\nccc\n".to_string());
        assert_eq!(doc.len(), 4);
        assert_eq!(doc.line(0), "a");
        assert_eq!(doc.line(1), "bb");
        assert_eq!(doc.line(2), "");
        assert_eq!(doc.line(3), "ccc");
        assert_eq!(doc.max_cols, 3);
        assert_eq!(TextDoc::new(String::new()).len(), 0);
    }

    #[test]
    fn large_file_opens_with_an_index() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.log");
        let chunk = "line of text with some words 0123456789\r\nsecond line\n";
        let count = 50 * 1024 * 1024 / chunk.len() + 1;
        let mut data = chunk.repeat(count);
        data.push_str("no final newline");
        std::fs::write(&p, &data).unwrap();
        let start = std::time::Instant::now();
        let l = run(&Location::local(&p)).unwrap();
        eprintln!("open of {} bytes: {:?}", data.len(), start.elapsed());
        assert!(l.note.as_deref().unwrap_or("").starts_with("Large file"));
        let Content::Text(doc) = l.content else {
            panic!("not text");
        };
        assert!(doc.large && doc.spans.is_empty());
        assert_eq!(doc.len(), count * 2 + 1);
        assert_eq!(doc.line(0), "line of text with some words 0123456789");
        assert_eq!(doc.line(1), "second line");
        assert_eq!(doc.line(count * 2), "no final newline");
        assert_eq!(l.bytes.len(), MAX_HEX);
    }

    #[test]
    fn size_text() {
        assert_eq!(format_size(10), "10 B");
        assert_eq!(format_size(1536), "1.5 KiB");
    }

    #[test]
    fn load_text_file_with_syntax() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.rs");
        std::fs::write(&p, "fn main() {\n    let x = 1;\n}\n").unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert!(l.kind.starts_with("text, UTF-8"), "{}", l.kind);
        assert!(l.kind.contains("Rust"), "{}", l.kind);
        let Content::Text(doc) = l.content else {
            panic!("not text");
        };
        assert_eq!(doc.len(), 3);
        assert!(!doc.spans.is_empty());
    }

    #[test]
    fn load_binary_and_image() {
        let dir = tempfile::tempdir().unwrap();
        let b = dir.path().join("a.bin");
        std::fs::write(&b, [0u8, 1, 2, 3]).unwrap();
        let l = run(&Location::local(&b)).unwrap();
        assert_eq!(l.kind, "hex");
        assert!(matches!(l.content, Content::Hex));
        let p = dir.path().join("a.png");
        std::fs::write(&p, png_bytes(7, 5)).unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert_eq!(l.kind, "image 7x5 png");
        let Content::Image(doc) = l.content else {
            panic!("not an image");
        };
        assert_eq!(doc.pixels.size, [7, 5]);
    }

    #[test]
    fn large_files_load_without_lost_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..HEAD * 3 + 17).map(|i| (i % 251) as u8).collect();
        let b = dir.path().join("a.bin");
        std::fs::write(&b, &data).unwrap();
        let l = run(&Location::local(&b)).unwrap();
        assert_eq!(*l.bytes, data);
        let mut img = image::RgbImage::new(300, 200);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgb([x as u8, y as u8, 7]);
        }
        let mut bmp = Vec::new();
        img.write_to(&mut Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .unwrap();
        let p = dir.path().join("a.bmp");
        std::fs::write(&p, &bmp).unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert_eq!(l.kind, "image 300x200 bmp");
    }

    #[test]
    fn load_svg() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.svg");
        std::fs::write(
            &p,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#,
        )
        .unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert_eq!(l.kind, "image 20x10 svg");
    }

    #[test]
    fn large_image_is_scaled_down() {
        let doc =
            decode_image(&png_bytes(5000, 10), Kind::Raster(image::ImageFormat::Png)).unwrap();
        assert_eq!((doc.width, doc.height), (5000, 10));
        assert_eq!(doc.pixels.size[0], MAX_SIDE as usize);
    }

    #[test]
    fn load_directory_summary() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), [0u8; 100]).unwrap();
        std::fs::write(dir.path().join("b"), [0u8; 50]).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let l = run(&Location::local(dir.path())).unwrap();
        assert_eq!(l.kind, "directory, 2 files, 1 directories");
        assert_eq!(l.size, Some(150));
        let Content::List { rows, .. } = l.content else {
            panic!("not a list");
        };
        assert_eq!(rows.len(), 3);
        assert!(rows[0].is_dir && rows[0].text == "sub");
        assert_eq!(rows[1].text, "a");
    }

    #[test]
    fn load_zip_listing() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        w.add_directory("d/", opts).unwrap();
        w.start_file("d/x.txt", opts).unwrap();
        w.write_all(b"hello").unwrap();
        w.start_file("top.txt", opts).unwrap();
        w.write_all(b"hi").unwrap();
        w.finish().unwrap();
        let l = run(&Location::local(&p)).unwrap();
        assert_eq!(l.kind, "zip archive, 3 entries");
        let Content::List { rows, .. } = l.content else {
            panic!("not a list");
        };
        let names: Vec<_> = rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(names, ["d", "d/x.txt", "top.txt"]);
        assert_eq!(rows[1].size, Some(5));
    }

    #[test]
    fn old_load_is_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "x").unwrap();
        let cancel = AtomicBool::new(true);
        let r = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(load(&Location::local(&p), OPTIONS, &cancel));
        assert_eq!(r.unwrap_err(), LoadError::Cancelled);
    }

    #[test]
    fn missing_file_fails() {
        let r = run(&Location::local("/nonexistent/file"));
        assert!(matches!(r, Err(LoadError::Failed(_))));
    }
}
