//! Hex dump of the bytes of a file.

use std::sync::Arc;

use super::{Content, LoadError, Loaded, MAX_HEX, format_size};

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

pub(super) fn hex_loaded(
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
