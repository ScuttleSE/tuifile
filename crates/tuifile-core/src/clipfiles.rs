//! The text formats of file lists in the clipboard.
//!
//! The format `text/uri-list` has one `file://` URI on each line. The
//! format `x-special/gnome-copied-files` has the word `copy` or `cut` on
//! the first line, then one URI on each line.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// The MIME type of a list of URIs.
pub const URI_LIST: &str = "text/uri-list";
/// The MIME type of a list of files that tells copy or cut.
pub const GNOME_FILES: &str = "x-special/gnome-copied-files";

/// Files in the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipFiles {
    /// True when the user cut the files. A paste then moves the files.
    pub cut: bool,
    /// The paths of the files.
    pub paths: Vec<PathBuf>,
}

/// Make a `file://` URI from an absolute path.
pub fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Read the path of a `file://` URI. Other URIs give `None`.
pub fn uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(OsString::from_vec(out)))
}

/// Make the text of `text/uri-list`.
pub fn encode_uri_list(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| file_uri(p) + "\r\n")
        .collect::<String>()
}

/// Read the paths of `text/uri-list`. Skip comments and other URIs.
pub fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(uri_path)
        .collect()
}

/// Make the text of `x-special/gnome-copied-files`.
pub fn encode_gnome(files: &ClipFiles) -> String {
    let mut out = String::from(if files.cut { "cut" } else { "copy" });
    for p in &files.paths {
        out.push('\n');
        out.push_str(&file_uri(p));
    }
    out
}

/// Read the text of `x-special/gnome-copied-files`.
pub fn parse_gnome(text: &str) -> Option<ClipFiles> {
    let mut lines = text.lines();
    let cut = match lines.next()?.trim() {
        "cut" => true,
        "copy" => false,
        _ => return None,
    };
    let paths = lines.map(str::trim).filter_map(uri_path).collect();
    Some(ClipFiles { cut, paths })
}

/// Read absolute paths from plain text, one on each line. Other lines
/// give `None` for all the text.
pub fn parse_plain_paths(text: &str) -> Option<Vec<PathBuf>> {
    let paths: Vec<PathBuf> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| uri_path(l.trim()).unwrap_or_else(|| PathBuf::from(l)))
        .collect();
    (!paths.is_empty() && paths.iter().all(|p| p.is_absolute())).then_some(paths)
}

/// Make plain text with one path on each line.
pub fn encode_plain(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Read the paths of a paste that a terminal makes when the user drops
/// files on it. Text with more than one line has one path or URI on each
/// line. Text with one line has shell words, for example
/// `'/a b' /c`. Text that is not absolute paths gives `None`.
pub fn parse_dropped_text(text: &str) -> Option<Vec<PathBuf>> {
    let text = text.trim_end_matches(['\r', '\n']);
    if text.contains('\n') {
        return parse_plain_paths(text);
    }
    let paths: Vec<PathBuf> = shell_words(text)?
        .into_iter()
        .map(|w| uri_path(&w).unwrap_or_else(|| PathBuf::from(w)))
        .collect();
    (!paths.is_empty() && paths.iter().all(|p| p.is_absolute())).then_some(paths)
}

/// Read the `file://` URIs that a terminal types when the user drops
/// files on it. Some terminals, for example Terminator, type the URIs
/// and do not paste them. Text with a word that is not a `file://` URI
/// gives `None`.
pub fn parse_typed_uris(text: &str) -> Option<Vec<PathBuf>> {
    let words = shell_words(text)?;
    if words.is_empty() || !words.iter().all(|w| w.starts_with("file://")) {
        return None;
    }
    words.iter().map(|w| uri_path(w)).collect()
}

/// Split text into words as a shell does. Spaces separate the words.
/// Single quotes, double quotes and a backslash keep a space in a word.
/// An open quote gives `None`.
fn shell_words(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        q => word.push(q),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => word.push(chars.next()?),
                        q => word.push(q),
                    }
                }
            }
            '\\' => {
                in_word = true;
                word.push(chars.next()?);
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_round_trip_with_special_bytes() {
        let paths = [
            PathBuf::from("/a b/c%d.txt"),
            PathBuf::from("/ä/ö"),
            PathBuf::from(OsString::from_vec(b"/x\xff\n".to_vec())),
        ];
        for p in &paths {
            let uri = file_uri(p);
            assert!(uri.is_ascii() && !uri.contains(' ') && !uri.contains('\n'));
            assert_eq!(uri_path(&uri).as_deref(), Some(p.as_path()));
        }
        assert_eq!(file_uri(Path::new("/a b")), "file:///a%20b");
        assert_eq!(uri_path("file://localhost/x"), Some(PathBuf::from("/x")));
        assert_eq!(uri_path("http://x/y"), None);
        assert_eq!(uri_path("file:///bad%zz"), None);
        assert_eq!(uri_path("file:///end%2"), None);
    }

    #[test]
    fn lists_round_trip() {
        let files = ClipFiles {
            cut: true,
            paths: vec![PathBuf::from("/a"), PathBuf::from("/b c")],
        };
        let list = encode_uri_list(&files.paths);
        assert_eq!(parse_uri_list(&format!("# comment\n{list}")), files.paths);
        assert_eq!(parse_gnome(&encode_gnome(&files)), Some(files.clone()));
        let copy = ClipFiles {
            cut: false,
            ..files.clone()
        };
        assert_eq!(parse_gnome(&encode_gnome(&copy)), Some(copy));
        assert_eq!(parse_gnome("other\nfile:///a"), None);
        assert_eq!(
            parse_plain_paths(&encode_plain(&files.paths)),
            Some(files.paths)
        );
        assert_eq!(parse_plain_paths("hello"), None);
        assert_eq!(parse_plain_paths(""), None);
    }

    #[test]
    fn typed_uris() {
        let p = PathBuf::from;
        assert_eq!(
            parse_typed_uris("file:///media/a%20b.mp4 'file:///c d' "),
            Some(vec![p("/media/a b.mp4"), p("/c d")])
        );
        assert_eq!(parse_typed_uris("/media/a"), None);
        assert_eq!(parse_typed_uris("curl file:///a"), None);
        assert_eq!(parse_typed_uris("file://host/a"), None);
        assert_eq!(parse_typed_uris(""), None);
    }

    #[test]
    fn dropped_text() {
        let p = |s: &str| PathBuf::from(s);
        let cases: &[(&str, Option<Vec<PathBuf>>)] = &[
            ("/a/b", Some(vec![p("/a/b")])),
            ("/a/b\n", Some(vec![p("/a/b")])),
            ("/a /b", Some(vec![p("/a"), p("/b")])),
            ("'/a b' /c", Some(vec![p("/a b"), p("/c")])),
            ("\"/a b\" /c\\ d", Some(vec![p("/a b"), p("/c d")])),
            ("/a b\n/c d\n", Some(vec![p("/a b"), p("/c d")])),
            (
                "file:///a%20b\r\nfile:///c\r\n",
                Some(vec![p("/a b"), p("/c")]),
            ),
            ("file:///a%20b file:///c", Some(vec![p("/a b"), p("/c")])),
            ("'/a b", None),
            ("ls -l", None),
            ("/a relative", None),
            ("", None),
            ("   ", None),
        ];
        for (text, want) in cases {
            assert_eq!(&parse_dropped_text(text), want, "text {text:?}");
        }
    }
}
