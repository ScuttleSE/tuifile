//! Read access to a file that one compressor made, for example `a.txt.gz`.
//!
//! The archive has one member. Its name is the name of the source without
//! the last extension.

use std::ffi::OsStr;
use std::io::{self, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use super::index::{Builder, Info, Loc, Source, normalize};
use super::{Codec, decompress};
use crate::entry::EntryKind;

fn member_name(source: &OsStr) -> PathBuf {
    let b = source.as_bytes();
    let stem = match b.iter().rposition(|&c| c == b'.') {
        Some(pos) if pos > 0 => &b[..pos],
        _ => b,
    };
    let stem = if stem.is_empty() {
        b"data".as_slice()
    } else {
        stem
    };
    normalize(stem).unwrap_or_else(|| PathBuf::from("/data"))
}

/// Add the one member to the builder.
pub(crate) fn list(source: &Source, codec: Codec, b: &mut Builder) -> Result<(), String> {
    let mut size = 0;
    if codec == Codec::Gz {
        // The gzip trailer has the size modulo 2^32 in the last 4 bytes.
        let file = source.open();
        let mut tail = [0u8; 4];
        if let Ok(len) = file.len()
            && len >= 4
            && file.read_exact_at(&mut tail, len - 4).is_ok()
        {
            size = u64::from(u32::from_le_bytes(tail));
        }
    }
    b.add(
        member_name(&source.name),
        Info {
            kind: EntryKind::File,
            size,
            mtime: 0,
            perm: 0o644,
            link: None,
        },
        Loc::Single,
    )?;
    Ok(())
}

/// Write the decompressed content to `w`.
pub(crate) fn extract(source: &Source, codec: Codec, w: &mut dyn Write) -> io::Result<()> {
    let mut r = decompress(codec, BufReader::new(source.open()))?;
    io::copy(&mut r, w)?;
    Ok(())
}
