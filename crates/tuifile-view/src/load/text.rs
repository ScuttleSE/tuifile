//! Text files: decoding, lines and formatting.

use std::borrow::Cow;
use std::ffi::OsStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{Content, LoadError, Loaded, MAX_HEX, MAX_JSON, Options, check, extension_lower};
use crate::highlight;

/// The bytes of a text. A small text is in memory. A large local file
/// is a memory map.
#[derive(Debug)]
enum Store {
    Owned(String),
    Mapped(memmap2::Mmap),
}

/// The lines of a text. A clone shares the data. A worker thread can
/// read the lines while the view reads them.
#[derive(Debug, Clone)]
pub struct LineSource {
    store: Arc<Store>,
    starts: Arc<Vec<usize>>,
}

impl LineSource {
    /// Make a line source from a text.
    pub fn from_text(text: String) -> Self {
        let mut starts = vec![0];
        let bytes = text.as_bytes();
        for i in memchr::memchr_iter(b'\n', bytes) {
            if i + 1 < bytes.len() {
                starts.push(i + 1);
            }
        }
        if text.is_empty() {
            starts.clear();
        }
        LineSource {
            store: Arc::new(Store::Owned(text)),
            starts: Arc::new(starts),
        }
    }

    /// Make a line source from a memory map and build the index of the
    /// line starts. Return `None` when `cancel` becomes true.
    ///
    /// The bytes must be UTF-8. A line with other bytes shows the
    /// replacement character.
    pub fn from_map(map: memmap2::Mmap, cancel: &AtomicBool) -> Option<Self> {
        let bytes: &[u8] = &map;
        let first = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            3
        } else {
            0
        };
        let mut starts = Vec::new();
        if bytes.len() > first {
            starts.push(first);
            for (n, i) in memchr::memchr_iter(b'\n', &bytes[first..]).enumerate() {
                if n % (1 << 16) == 0 && cancel.load(Ordering::Relaxed) {
                    return None;
                }
                if first + i + 1 < bytes.len() {
                    starts.push(first + i + 1);
                }
            }
        }
        Some(LineSource {
            store: Arc::new(Store::Mapped(map)),
            starts: Arc::new(starts),
        })
    }

    fn bytes(&self) -> &[u8] {
        match &*self.store {
            Store::Owned(s) => s.as_bytes(),
            Store::Mapped(m) => m,
        }
    }

    /// The number of lines.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    fn range(&self, i: usize) -> Option<(usize, usize)> {
        let start = *self.starts.get(i)?;
        let end = self
            .starts
            .get(i + 1)
            .copied()
            .unwrap_or_else(|| self.bytes().len());
        let line = &self.bytes()[start..end];
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        Some((start, start + line.len()))
    }

    /// The text of line `i` without the line end.
    pub fn line(&self, i: usize) -> Cow<'_, str> {
        let Some((start, end)) = self.range(i) else {
            return Cow::Borrowed("");
        };
        self.decode(start, end)
    }

    /// The first `max` bytes of line `i` without the line end. The view
    /// uses it so that a very long line does not slow down the drawing.
    pub fn line_clip(&self, i: usize, max: usize) -> Cow<'_, str> {
        let Some((start, end)) = self.range(i) else {
            return Cow::Borrowed("");
        };
        let end = end.min(start.saturating_add(max));
        match &*self.store {
            Store::Owned(s) => {
                let mut end = end;
                while !s.is_char_boundary(end) {
                    end -= 1;
                }
                Cow::Borrowed(&s[start..end])
            }
            Store::Mapped(_) => self.decode(start, end),
        }
    }

    fn decode(&self, start: usize, end: usize) -> Cow<'_, str> {
        match &*self.store {
            // The offsets of an owned text are on character boundaries.
            Store::Owned(s) => Cow::Borrowed(s.get(start..end).unwrap_or("")),
            Store::Mapped(m) => String::from_utf8_lossy(&m[start..end]),
        }
    }

    /// The first `max` bytes of the data.
    pub fn head(&self, max: usize) -> Vec<u8> {
        let b = self.bytes();
        b[..b.len().min(max)].to_vec()
    }
}

/// A text that the viewer can show.
#[derive(Debug)]
pub struct TextDoc {
    /// The lines.
    pub source: LineSource,
    /// The colored spans of the first lines. A line that has no entry
    /// here has the normal color.
    pub spans: Vec<Vec<Span>>,
    /// The number of characters in the longest line.
    pub max_cols: usize,
    /// True for a large file. The viewer shows no colors and no wrap.
    pub large: bool,
}

/// A part of a line with one color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The end of the span as a byte offset in the line.
    pub end: u32,
    /// The color as red, green and blue.
    pub rgb: [u8; 3],
}

impl Default for TextDoc {
    fn default() -> Self {
        TextDoc::new(String::new())
    }
}

impl TextDoc {
    /// Make a document from a text. It has no colors.
    pub fn new(text: String) -> Self {
        let source = LineSource::from_text(text);
        let max_cols = (0..source.len())
            .map(|i| source.line(i).chars().take(5000).count())
            .max()
            .unwrap_or(0);
        TextDoc {
            source,
            spans: Vec::new(),
            max_cols,
            large: false,
        }
    }

    /// Make a large document from a memory map. It has no colors.
    /// Return `None` when `cancel` becomes true.
    pub fn from_map(map: memmap2::Mmap, cancel: &AtomicBool) -> Option<Self> {
        let source = LineSource::from_map(map, cancel)?;
        // The width comes from the byte length. It is an upper limit.
        let max_cols = source
            .starts
            .windows(2)
            .map(|w| w[1] - w[0])
            .max()
            .unwrap_or_else(|| source.bytes().len())
            .min(5000);
        Some(TextDoc {
            source,
            spans: Vec::new(),
            max_cols,
            large: true,
        })
    }

    /// The number of lines.
    pub fn len(&self) -> usize {
        self.source.len()
    }

    /// The text of line `i` without the line end.
    pub fn line(&self, i: usize) -> Cow<'_, str> {
        self.source.line(i)
    }

    /// The full text.
    pub fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(self.source.bytes())
    }
}

/// Decode bytes to text. The function returns the text and the name of
/// the encoding.
///
/// It tries UTF-8 first. It uses a detector for other encodings.
pub fn decode_text(bytes: &[u8]) -> (String, String) {
    decode_text_with(bytes, None)
}

/// Decode bytes to text with an encoding that the user selected.
///
/// With `None`, the function detects the encoding as `decode_text`
/// does. With an encoding, the function uses it and removes a byte
/// order mark of the same encoding. Wrong bytes give the replacement
/// character.
pub fn decode_text_with(
    bytes: &[u8],
    forced: Option<&'static encoding_rs::Encoding>,
) -> (String, String) {
    if let Some(enc) = forced {
        let (text, _) = enc.decode_with_bom_removal(bytes);
        return (text.into_owned(), enc.name().to_string());
    }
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

/// The structured formats that the viewer formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Structured {
    /// JSON.
    Json,
    /// TOML.
    Toml,
    /// YAML.
    Yaml,
}

impl Structured {
    /// Find the format from a lowercase file extension.
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext {
            "json" => Some(Structured::Json),
            "toml" => Some(Structured::Toml),
            "yaml" | "yml" => Some(Structured::Yaml),
            _ => None,
        }
    }

    /// The name of the format.
    pub fn name(self) -> &'static str {
        match self {
            Structured::Json => "JSON",
            Structured::Toml => "TOML",
            Structured::Yaml => "YAML",
        }
    }

    /// Parse the text and write it again with indentation. The keys keep
    /// their order. The error text tells why the parse failed.
    pub fn format(self, text: &str) -> Result<String, String> {
        match self {
            Structured::Json => {
                let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
            }
            Structured::Toml => {
                let v: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
                toml::to_string_pretty(&v).map_err(|e| e.to_string())
            }
            Structured::Yaml => {
                let v: serde_yaml_ng::Value =
                    serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
                serde_yaml_ng::to_string(&v).map_err(|e| e.to_string())
            }
        }
    }
}

/// Format the text of a file of a structured type.
///
/// Return `None` when the text is longer than `MAX_JSON` bytes. The
/// viewer does not format such a text.
pub fn format_structured(format: Structured, text: &str) -> Option<Result<String, String>> {
    if text.len() >= MAX_JSON {
        return None;
    }
    Some(super::guarded(|| format.format(text)))
}

/// Make the result for a text file.
pub(super) fn load_text(
    bytes: Vec<u8>,
    name: &OsStr,
    size: u64,
    truncated: bool,
    mut note: Option<String>,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let mut bytes = bytes;
    let (mut text, encoding) = decode_text_with(&bytes, options.encoding);
    let ext = extension_lower(name);
    let mut label = format!("text, {encoding}");
    if let Some(format) = Structured::from_extension(&ext)
        && !truncated
        && let Some(result) = format_structured(format, &text)
    {
        match result {
            Ok(formatted) => {
                text = formatted;
                label.push_str(&format!(", {} (formatted)", format.name()));
            }
            Err(e) => {
                let first = e.lines().next().unwrap_or_default();
                note = Some(format!("Not valid {}: {first}", format.name()));
            }
        }
    }
    let syntax_name = ext;
    check(cancel)?;
    let mut doc = TextDoc::new(text);
    if let Some(lang) = highlight::highlight(&mut doc, &syntax_name, name, options.dark, cancel) {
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

/// Map a large local file and index its lines.
///
/// The head of the file must be UTF-8. Return `Ok(None)` when it is not.
pub(super) fn load_mapped(
    path: &std::path::Path,
    head: &[u8],
    size: u64,
    note: Option<String>,
    cancel: &AtomicBool,
) -> Result<Option<Loaded>, LoadError> {
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(head)
        && enc != encoding_rs::UTF_8
    {
        return Ok(None);
    }
    if let Err(e) = std::str::from_utf8(head)
        && e.error_len().is_some()
    {
        return Ok(None);
    }
    let file = std::fs::File::open(path)
        .map_err(|e| LoadError::Failed(format!("{}: {e}", path.display())))?;
    #[allow(unsafe_code)]
    // SAFETY: The map is read only. The viewer reads the bytes as
    // data. A change of the file by another program can give wrong
    // text. A cut of the file can stop the viewer. This is a known limit.
    let map = unsafe { memmap2::Mmap::map(&file) }
        .map_err(|e| LoadError::Failed(format!("{}: {e}", path.display())))?;
    let Some(doc) = TextDoc::from_map(map, cancel) else {
        return Err(LoadError::Cancelled);
    };
    let bytes = doc.source.head(MAX_HEX);
    let warn = "Large file: no syntax colors, no wrap.";
    Ok(Some(Loaded {
        kind: "text, UTF-8, large".to_string(),
        size: Some(size),
        note: Some(match note {
            Some(n) => format!("{warn} {n}"),
            None => warn.to_string(),
        }),
        bytes: Arc::new(bytes),
        content: Content::Text(doc),
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn mapped(content: &[u8]) -> TextDoc {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f.txt");
        std::fs::write(&p, content).unwrap();
        let file = std::fs::File::open(&p).unwrap();
        #[allow(unsafe_code)]
        // SAFETY: The test does not change the file while it is mapped.
        let map = unsafe { memmap2::Mmap::map(&file) }.unwrap();
        TextDoc::from_map(map, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn index_with_mixed_line_ends() {
        let doc = mapped(b"one\r\ntwo\n\nthree\r\nlast");
        assert_eq!(doc.len(), 5);
        let lines: Vec<_> = (0..5).map(|i| doc.line(i).into_owned()).collect();
        assert_eq!(lines, ["one", "two", "", "three", "last"]);
        assert_eq!(doc.line(9), "");
        assert!(doc.large);
    }

    #[test]
    fn index_with_final_newline_and_bom() {
        let doc = mapped(b"\xEF\xBB\xBFa\nb\n");
        assert_eq!(doc.len(), 2);
        assert_eq!(doc.line(0), "a");
        assert_eq!(doc.line(1), "b");
        assert_eq!(mapped(b"").len(), 0);
        assert_eq!(mapped(b"\n").len(), 1);
    }

    #[test]
    fn mapped_line_is_decoded_lossily() {
        let doc = mapped(b"a\xFFb\nok\n");
        assert_eq!(doc.line(0), "a\u{FFFD}b");
        assert_eq!(doc.line(1), "ok");
    }

    #[test]
    fn line_clip_limits_the_bytes() {
        let doc = mapped(b"abcdefgh\nxy\n");
        assert_eq!(doc.source.line_clip(0, 3), "abc");
        assert_eq!(doc.source.line_clip(1, 3), "xy");
        let small = TextDoc::new("ééé".to_string());
        assert_eq!(small.source.line_clip(0, 3), "é");
    }

    #[test]
    fn cancelled_index_gives_none() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f.txt");
        std::fs::write(&p, "a\n".repeat(200_000)).unwrap();
        let file = std::fs::File::open(&p).unwrap();
        #[allow(unsafe_code)]
        // SAFETY: The test does not change the file while it is mapped.
        let map = unsafe { memmap2::Mmap::map(&file) }.unwrap();
        assert!(TextDoc::from_map(map, &AtomicBool::new(true)).is_none());
    }
}
