//! Syntax highlighting with syntect.

use std::ffi::OsStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;

use crate::load::{Span, TextDoc};

/// The maximum number of lines that get colors.
pub const MAX_LINES: usize = 20_000;
/// A line that is longer than this has no colors.
const MAX_LINE_BYTES: usize = 5000;

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn themes() -> &'static ThemeSet {
    static SET: OnceLock<ThemeSet> = OnceLock::new();
    SET.get_or_init(ThemeSet::load_defaults)
}

/// Add colors to the first lines of a document.
///
/// The function selects the syntax by extension, by file name and by the
/// first line. It returns the name of the syntax. It returns `None` when
/// no syntax fits or when the load is cancelled.
pub fn highlight(
    doc: &mut TextDoc,
    extension: &str,
    name: &OsStr,
    dark: bool,
    cancel: &AtomicBool,
) -> Option<String> {
    let set = syntaxes();
    let syntax = set
        .find_syntax_by_extension(extension)
        .or_else(|| set.find_syntax_by_extension(&name.to_string_lossy()))
        .or_else(|| set.find_syntax_by_first_line(&doc.line(0)))?;
    if syntax.name == "Plain Text" {
        return None;
    }
    let theme_name = if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let theme = themes().themes.get(theme_name)?;
    let mut h = HighlightLines::new(syntax, theme);
    let count = doc.len().min(MAX_LINES);
    let mut all = Vec::with_capacity(count);
    for i in 0..count {
        if i % 256 == 0 && cancel.load(Ordering::Relaxed) {
            return None;
        }
        let line = doc.line(i);
        if line.len() > MAX_LINE_BYTES {
            all.push(Vec::new());
            continue;
        }
        let mut with_end = String::with_capacity(line.len() + 1);
        with_end.push_str(&line);
        with_end.push('\n');
        let Ok(ranges) = h.highlight_line(&with_end, set) else {
            all.push(Vec::new());
            continue;
        };
        let mut spans = Vec::with_capacity(ranges.len());
        let mut end = 0usize;
        for (style, text) in ranges {
            end = (end + text.len()).min(line.len());
            let c = style.foreground;
            spans.push(Span {
                end: end as u32,
                rgb: [c.r, c.g, c.b],
            });
        }
        all.push(spans);
    }
    doc.spans = all;
    Some(syntax.name.clone())
}
