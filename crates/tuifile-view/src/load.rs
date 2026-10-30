//! Load a file or a directory for the viewer.
//!
//! The code in this module does not need a window. The loader runs in a
//! background thread. It checks a cancel flag between its stages.

use std::ffi::OsStr;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::ColorImage;
use tokio::io::{AsyncRead, AsyncReadExt};
use tuifile_core::archive::{self, ArchiveVfs};
use tuifile_core::entry::Entry;
use tuifile_core::location::Location;
use tuifile_core::vfs::{DEFAULT_BATCH, Vfs, VfsError};

use crate::highlight;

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
/// The maximum number of pixels on one side of a decoded image.
pub const MAX_SIDE: u32 = 4096;
/// The number of bytes that decide if a file is text.
const HEAD: usize = 8192;
/// The maximum number of EXIF fields that the viewer shows.
const MAX_EXIF: usize = 40;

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
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// True when the background is dark. This selects the syntax theme.
    pub dark: bool,
}

/// A text that the viewer can show.
#[derive(Debug, Default)]
pub struct TextDoc {
    /// The full text.
    pub text: String,
    /// The byte offset of the start of each line.
    pub starts: Vec<usize>,
    /// The colored spans of the first lines. A line that has no entry
    /// here has the normal color.
    pub spans: Vec<Vec<Span>>,
    /// The number of characters in the longest line.
    pub max_cols: usize,
}

/// A part of a line with one color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The end of the span as a byte offset in the line.
    pub end: u32,
    /// The color as red, green and blue.
    pub rgb: [u8; 3],
}

impl TextDoc {
    /// Make a document from a text. It has no colors.
    pub fn new(text: String) -> Self {
        let mut starts = vec![0];
        let bytes = text.as_bytes();
        for (i, b) in bytes.iter().enumerate() {
            if *b == b'\n' && i + 1 < bytes.len() {
                starts.push(i + 1);
            }
        }
        if text.is_empty() {
            starts.clear();
        }
        let mut doc = TextDoc {
            text,
            starts,
            spans: Vec::new(),
            max_cols: 0,
        };
        doc.max_cols = (0..doc.len())
            .map(|i| doc.line(i).chars().take(5000).count())
            .max()
            .unwrap_or(0);
        doc
    }

    /// The number of lines.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// The text of line `i` without the line end.
    pub fn line(&self, i: usize) -> &str {
        let Some(&start) = self.starts.get(i) else {
            return "";
        };
        let end = self.starts.get(i + 1).copied().unwrap_or(self.text.len());
        let line = &self.text[start..end];
        let line = line.strip_suffix('\n').unwrap_or(line);
        line.strip_suffix('\r').unwrap_or(line)
    }
}

/// One row of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    /// The path or the name.
    pub text: String,
    /// The size in bytes. A directory has no size.
    pub size: Option<u64>,
    /// True for a directory.
    pub is_dir: bool,
}

/// A decoded image.
pub struct ImageDoc {
    /// The pixels. A large image has a smaller copy here.
    pub pixels: ColorImage,
    /// The width of the file in pixels.
    pub width: u32,
    /// The height of the file in pixels.
    pub height: u32,
    /// The EXIF fields as name and value.
    pub exif: Vec<(String, String)>,
}

impl std::fmt::Debug for ImageDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageDoc({}x{})", self.width, self.height)
    }
}

/// The content that the viewer shows.
#[derive(Debug)]
pub enum Content {
    /// A text with line numbers.
    Text(TextDoc),
    /// A hex dump of the bytes.
    Hex,
    /// An image.
    Image(ImageDoc),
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

/// Find the kind of a file from its first bytes and its name.
pub fn classify(head: &[u8], name: &OsStr) -> Kind {
    if let Ok(format) = image::guess_format(head) {
        return Kind::Raster(format);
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

/// Decode bytes to text. The function returns the text and the name of
/// the encoding.
///
/// It tries UTF-8 first. It uses a detector for other encodings.
pub fn decode_text(bytes: &[u8]) -> (String, String) {
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, _) = enc.decode_with_bom_removal(bytes);
        return (text.into_owned(), enc.name().to_string());
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => return (s.to_string(), "UTF-8".to_string()),
        Err(e) if e.error_len().is_none() && bytes.len() - e.valid_up_to() < 4 => {
            // The read ended inside a character. Cut the partial character.
            let valid = &bytes[..e.valid_up_to()];
            if let Ok(s) = std::str::from_utf8(valid) {
                return (s.to_string(), "UTF-8".to_string());
            }
        }
        Err(_) => {}
    }
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(bytes, true);
    let enc = detector.guess(None, true);
    let (text, _, _) = enc.decode(bytes);
    (text.into_owned(), enc.name().to_string())
}

/// Make one row of a hex dump: the offset, 16 bytes in hex and the text.
pub fn hex_row(offset: usize, bytes: &[u8]) -> String {
    let mut s = format!("{offset:08x} ");
    for i in 0..16 {
        if i == 8 {
            s.push(' ');
        }
        match bytes.get(i) {
            Some(b) => s.push_str(&format!(" {b:02x}")),
            None => s.push_str("   "),
        }
    }
    s.push_str("  |");
    s.extend(bytes.iter().map(|&b| {
        if (0x20..0x7f).contains(&b) {
            b as char
        } else {
            '.'
        }
    }));
    s.push('|');
    s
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

/// Format JSON bytes with indentation. Return `None` when the bytes are
/// not JSON or are too long.
pub fn pretty_json(bytes: &[u8]) -> Option<String> {
    if bytes.len() >= MAX_JSON {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    serde_json::to_string_pretty(&value).ok()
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
pub async fn load(
    location: &Location,
    options: Options,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let vfs = &location.vfs;
    let path = &location.path;
    let meta = vfs.metadata(path).await?;
    check(cancel)?;
    if meta.is_dir_like() {
        return load_dir(location, cancel).await;
    }
    let name = path.file_name().unwrap_or_default();
    let size = meta.size();

    let archive_format = if location.is_local() {
        archive::detect(path).ok().flatten()
    } else {
        archive::format_from_name(name)
    };
    if let Some(format) = archive_format {
        return load_archive(location, format.name(), size, cancel).await;
    }

    let mut reader = vfs.open_read(path).await?;
    let mut bytes = Vec::new();
    let more = read_more(&mut reader, &mut bytes, HEAD, path, cancel).await?;
    let kind = classify(&bytes, name);
    let limit = match kind {
        Kind::Raster(_) | Kind::Svg => MAX_IMAGE,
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
            match decode_image(&bytes, kind) {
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
        Kind::Text => {
            let (mut text, encoding) = decode_text(&bytes);
            let ext = extension_lower(name);
            let mut label = format!("text, {encoding}");
            let mut syntax_name = ext.clone();
            if ext == "json"
                && !truncated
                && let Some(p) = pretty_json(&bytes)
            {
                text = p;
                label.push_str(", JSON (formatted)");
                syntax_name = "json".to_string();
            }
            check(cancel)?;
            let mut doc = TextDoc::new(text);
            if let Some(lang) =
                highlight::highlight(&mut doc, &syntax_name, name, options.dark, cancel)
            {
                label.push_str(", ");
                label.push_str(&lang);
            }
            check(cancel)?;
            bytes.truncate(MAX_HEX);
            Ok(Loaded {
                kind: label,
                size: Some(size),
                note,
                bytes: Arc::new(bytes),
                content: Content::Text(doc),
            })
        }
        _ => hex_loaded(bytes, size, note, "hex"),
    }
}

fn hex_loaded(
    mut bytes: Vec<u8>,
    size: u64,
    mut note: Option<String>,
    label: &str,
) -> Result<Loaded, LoadError> {
    if bytes.len() > MAX_HEX {
        bytes.truncate(MAX_HEX);
        note.get_or_insert_with(|| {
            format!(
                "The file is longer. The hex view shows the first {}.",
                format_size(MAX_HEX as u64)
            )
        });
    }
    Ok(Loaded {
        kind: label.to_string(),
        size: Some(size),
        note,
        bytes: Arc::new(bytes),
        content: Content::Hex,
    })
}

async fn load_dir(location: &Location, cancel: &AtomicBool) -> Result<Loaded, LoadError> {
    let mut rx = location.vfs.read_dir(&location.path, DEFAULT_BATCH);
    let mut entries: Vec<Entry> = Vec::new();
    while let Some(batch) = rx.recv().await {
        check(cancel)?;
        entries.extend(batch?);
    }
    let dirs = entries.iter().filter(|e| e.is_dir_like()).count();
    let files = entries.len() - dirs;
    let total: u64 = entries
        .iter()
        .filter(|e| !e.is_dir_like())
        .map(Entry::size)
        .sum();
    entries.sort_by(|a, b| {
        b.is_dir_like()
            .cmp(&a.is_dir_like())
            .then_with(|| a.name().cmp(b.name()))
    });
    let rows: Vec<ListRow> = entries
        .iter()
        .take(MAX_DIR_NAMES)
        .map(|e| ListRow {
            text: e.name().to_string_lossy().into_owned(),
            size: (!e.is_dir_like()).then(|| e.size()),
            is_dir: e.is_dir_like(),
        })
        .collect();
    let header = vec![format!(
        "{files} files, {dirs} directories, {} in the files",
        format_size(total)
    )];
    let note = (entries.len() > MAX_DIR_NAMES)
        .then(|| format!("The list shows the first {MAX_DIR_NAMES} names."));
    Ok(Loaded {
        kind: format!("directory, {files} files, {dirs} directories"),
        size: Some(total),
        note,
        bytes: Arc::new(Vec::new()),
        content: Content::List { header, rows },
    })
}

async fn load_archive(
    location: &Location,
    format: &str,
    size: u64,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let vfs: Arc<dyn Vfs> = Arc::new(ArchiveVfs::new(location.clone()));
    let mut stack = vec![std::path::PathBuf::from("/")];
    let mut rows: Vec<ListRow> = Vec::new();
    let mut truncated = false;
    'walk: while let Some(dir) = stack.pop() {
        let mut rx = vfs.read_dir(&dir, DEFAULT_BATCH);
        while let Some(batch) = rx.recv().await {
            check(cancel)?;
            for e in batch? {
                if rows.len() >= MAX_ARCHIVE_ENTRIES {
                    truncated = true;
                    break 'walk;
                }
                let full = dir.join(e.name());
                if e.is_dir_like() {
                    stack.push(full.clone());
                }
                rows.push(ListRow {
                    text: full.to_string_lossy().trim_start_matches('/').to_string(),
                    size: (!e.is_dir_like()).then(|| e.size()),
                    is_dir: e.is_dir_like(),
                });
            }
        }
    }
    rows.sort_by(|a, b| a.text.cmp(&b.text));
    let note =
        truncated.then(|| format!("The list shows the first {MAX_ARCHIVE_ENTRIES} entries."));
    Ok(Loaded {
        kind: format!("{format} archive, {} entries", rows.len()),
        size: Some(size),
        note,
        bytes: Arc::new(Vec::new()),
        content: Content::List {
            header: Vec::new(),
            rows,
        },
    })
}

/// Decode an image. A large image gets a smaller copy.
pub fn decode_image(bytes: &[u8], kind: Kind) -> Result<ImageDoc, String> {
    match kind {
        Kind::Svg => decode_svg(bytes),
        Kind::Raster(format) => {
            let img =
                image::load_from_memory_with_format(bytes, format).map_err(|e| e.to_string())?;
            let (width, height) = (img.width(), img.height());
            let img = if width.max(height) > MAX_SIDE {
                img.thumbnail(MAX_SIDE, MAX_SIDE)
            } else {
                img
            };
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let exif = if matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Tiff) {
                read_exif(bytes)
            } else {
                Vec::new()
            };
            Ok(ImageDoc {
                pixels: ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
                width,
                height,
                exif,
            })
        }
        _ => Err("not an image".to_string()),
    }
}

fn decode_svg(bytes: &[u8]) -> Result<ImageDoc, String> {
    use resvg::{tiny_skia, usvg};
    let tree =
        usvg::Tree::from_data(bytes, &usvg::Options::default()).map_err(|e| e.to_string())?;
    let size = tree.size();
    let (w, h) = (size.width().max(1.0), size.height().max(1.0));
    let longest = w.max(h);
    let scale = if longest < 1024.0 {
        1024.0 / longest
    } else {
        (MAX_SIDE as f32 / longest).min(1.0)
    };
    let pw = ((w * scale).round() as u32).clamp(1, MAX_SIDE);
    let ph = ((h * scale).round() as u32).clamp(1, MAX_SIDE);
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or("the image is too large")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h),
        &mut pixmap.as_mut(),
    );
    Ok(ImageDoc {
        pixels: ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], pixmap.data()),
        width: w.round() as u32,
        height: h.round() as u32,
        exif: Vec::new(),
    })
}

/// Read the EXIF fields of a JPEG or TIFF file.
pub fn read_exif(bytes: &[u8]) -> Vec<(String, String)> {
    let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)) else {
        return Vec::new();
    };
    exif.fields()
        .filter(|f| f.ifd_num == exif::In::PRIMARY)
        .map(|f| {
            (
                f.tag.to_string(),
                f.display_value().with_unit(&exif).to_string(),
            )
        })
        .filter(|(_, v)| v.len() <= 200)
        .take(MAX_EXIF)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;

    const OPTIONS: Options = Options { dark: true };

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
        assert_eq!(classify(b"<svg></svg>", OsStr::new("a.SVG")), Kind::Svg);
        assert_eq!(classify(b"hello\n", OsStr::new("a.txt")), Kind::Text);
        assert_eq!(classify(&[1, 2, 0, 3], OsStr::new("a.bin")), Kind::Binary);
        assert_eq!(classify(b"", OsStr::new("empty")), Kind::Text);
        assert!(is_text(&[0xff, 0xfe, b'a', 0]));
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
    fn json_pretty_print() {
        let p = pretty_json(br#"{"b":1,"a":[1,2]}"#).unwrap();
        assert!(p.starts_with("{\n  \"b\": 1,"), "{p}");
        assert!(pretty_json(b"{oops").is_none());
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
