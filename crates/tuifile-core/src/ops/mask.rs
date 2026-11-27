//! The name mask of a copy or a move, for example `*.bak`.
//!
//! The mask has the syntax of Double Commander. The last `.` divides the
//! mask into a name part and an extension part. The name part applies to
//! the base name of the entry. The extension part applies to the
//! extension. In each part, `*` is the full original part and `?` is the
//! character of the original part at the same position.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

/// The mask that keeps each name.
pub const KEEP_NAME: &str = "*.*";

/// A parsed name mask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameMask {
    name: String,
    ext: Option<String>,
}

/// The error of an incorrect mask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaskError {
    /// The mask is empty.
    Empty,
    /// The mask contains `/` or a NUL character.
    BadChar,
}

impl std::fmt::Display for MaskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MaskError::Empty => write!(f, "The target pattern is empty"),
            MaskError::BadChar => write!(f, "The target pattern must not contain \"/\""),
        }
    }
}

impl std::error::Error for MaskError {}

impl NameMask {
    /// Parse a mask. Spaces at the start and at the end are removed.
    pub fn parse(text: &str) -> Result<Self, MaskError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(MaskError::Empty);
        }
        if text.contains(['/', '\0']) {
            return Err(MaskError::BadChar);
        }
        Ok(match text.rfind('.') {
            Some(i) => Self {
                name: text[..i].to_string(),
                ext: Some(text[i + 1..].to_string()),
            },
            None => Self {
                name: text.to_string(),
                ext: None,
            },
        })
    }

    /// True when the mask gives each name without a change.
    pub fn keeps_names(&self) -> bool {
        self.name == "*" && self.ext.as_deref() == Some("*")
    }

    /// The new name for `name`.
    ///
    /// A `.` at the start of `name` is a part of the base name. Thus
    /// `.bashrc` has no extension. When the extension part of the result
    /// is empty, the result has no `.` at the end.
    pub fn apply(&self, name: &OsStr) -> OsString {
        let bytes = name.as_bytes();
        let split = bytes
            .iter()
            .rposition(|&b| b == b'.')
            .filter(|&i| i > 0 && bytes[..i].iter().any(|&b| b != b'.'));
        let (base, ext) = match split {
            Some(i) => (&bytes[..i], &bytes[i + 1..]),
            None => (bytes, &[][..]),
        };
        let mut out = expand(&self.name, base);
        if let Some(mask) = &self.ext {
            let e = expand(mask, ext);
            if !e.is_empty() {
                out.push(b'.');
                out.extend_from_slice(&e);
            }
        }
        OsString::from_vec(out)
    }
}

/// Expand one part of the mask for one part of the name.
fn expand(mask: &str, part: &[u8]) -> Vec<u8> {
    // `?` counts characters when the part is valid UTF-8, else bytes.
    let units: Vec<&[u8]> = match std::str::from_utf8(part) {
        Ok(s) => s
            .char_indices()
            .map(|(i, c)| &part[i..i + c.len_utf8()])
            .collect(),
        Err(_) => part.chunks(1).collect(),
    };
    let mut out = Vec::new();
    for (pos, c) in mask.chars().enumerate() {
        match c {
            '*' => out.extend_from_slice(part),
            '?' => {
                if let Some(u) = units.get(pos) {
                    out.extend_from_slice(u);
                }
            }
            c => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    out
}

/// True when `name` can be the name of a new entry.
pub fn valid_target_name(name: &OsStr) -> bool {
    let b = name.as_bytes();
    !b.is_empty() && b != b"." && b != b".." && !b.contains(&b'/') && !b.contains(&0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn run(mask: &str, name: &str) -> String {
        NameMask::parse(mask)
            .unwrap()
            .apply(OsStr::new(name))
            .into_string()
            .unwrap()
    }

    #[test]
    fn mask_table() {
        let table = [
            ("*.*", "file.txt", "file.txt"),
            ("*.*", "Makefile", "Makefile"),
            ("*.*", "a.tar.gz", "a.tar.gz"),
            ("*.bak", "file.txt", "file.bak"),
            ("*.bak", "Makefile", "Makefile.bak"),
            ("*", "file.txt", "file"),
            ("new_*.*", "file.txt", "new_file.txt"),
            ("*_old.*", "a.tar.gz", "a.tar_old.gz"),
            ("???.*", "abcdef.txt", "abc.txt"),
            ("?????.*", "ab.txt", "ab.txt"),
            ("*.?", "file.txt", "file.t"),
            ("x.y", "file.txt", "x.y"),
            ("*.bak", ".bashrc", ".bashrc.bak"),
            ("*.*", ".bashrc", ".bashrc"),
            ("*.", "file.txt", "file"),
            ("?é.*", "äöü.txt", "äé.txt"),
        ];
        for (mask, name, want) in table {
            assert_eq!(run(mask, name), want, "{mask} on {name}");
        }
    }

    #[test]
    fn mask_keeps_bytes_of_non_utf8_names() {
        let name = OsStr::from_bytes(b"a\xffb.txt");
        let m = NameMask::parse("*.bak").unwrap();
        assert_eq!(m.apply(name).as_bytes(), b"a\xffb.bak");
        let m = NameMask::parse("??.*").unwrap();
        assert_eq!(m.apply(name).as_bytes(), b"a\xff.txt");
    }

    #[test]
    fn bad_masks_are_refused() {
        assert_eq!(NameMask::parse("  "), Err(MaskError::Empty));
        assert_eq!(NameMask::parse("a/*"), Err(MaskError::BadChar));
        assert!(NameMask::parse(" *.* ").unwrap().keeps_names());
        assert!(!NameMask::parse("*.bak").unwrap().keeps_names());
        assert!(!NameMask::parse("*").unwrap().keeps_names());
    }

    #[test]
    fn target_names_are_checked() {
        for bad in ["", ".", ".."] {
            assert!(!valid_target_name(OsStr::new(bad)), "{bad}");
        }
        assert!(valid_target_name(OsStr::new("a.bak")));
        assert!(valid_target_name(OsStr::new("..a")));
    }
}
