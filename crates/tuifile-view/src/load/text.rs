//! Text files: decoding, lines and formatting.

use std::ffi::OsStr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::{Content, LoadError, Loaded, MAX_HEX, MAX_JSON, Options, check, extension_lower};
use crate::highlight;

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
    Some(format.format(text))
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
    let (mut text, encoding) = decode_text(&bytes);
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
