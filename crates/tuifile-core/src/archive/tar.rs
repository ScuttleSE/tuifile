//! Read access to tar archives, plain or compressed.

use std::io::{self, BufReader, Read, Write};

use tar::EntryType;

use super::index::{Builder, Info, Loc, Source, normalize};
use super::{Codec, decompress};
use crate::entry::EntryKind;

fn stream(source: &Source, codec: Codec) -> io::Result<Box<dyn Read>> {
    decompress(codec, BufReader::new(source.open()))
}

/// Add the members of a tar archive to the builder.
pub(crate) fn list(source: &Source, codec: Codec, b: &mut Builder) -> Result<(), String> {
    let reader = stream(source, codec).map_err(|e| e.to_string())?;
    let mut ar = tar::Archive::new(reader);
    let entries = ar.entries().map_err(|e| e.to_string())?;
    for (n, entry) in entries.enumerate() {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = match entry.header().entry_type() {
            EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse | EntryType::Link => {
                EntryKind::File
            }
            EntryType::Directory => EntryKind::Dir,
            EntryType::Symlink => EntryKind::Symlink,
            EntryType::Char => EntryKind::CharDevice,
            EntryType::Block => EntryKind::BlockDevice,
            EntryType::Fifo => EntryKind::Fifo,
            _ => continue,
        };
        let Some(path) = normalize(&entry.path_bytes()) else {
            continue;
        };
        let link = if kind == EntryKind::Symlink {
            entry.link_name_bytes().map(|l| l.to_vec())
        } else {
            None
        };
        let header = entry.header();
        b.add(
            path,
            Info {
                kind,
                size: entry.size(),
                mtime: i64::try_from(header.mtime().unwrap_or(0)).unwrap_or(0),
                perm: header.mode().unwrap_or(0o644),
                link,
            },
            Loc::Seq(n),
        )?;
    }
    Ok(())
}

/// Write the content of the member with the number `seq` to `w`.
pub(crate) fn extract(
    source: &Source,
    codec: Codec,
    seq: usize,
    w: &mut dyn Write,
) -> io::Result<()> {
    let mut ar = tar::Archive::new(stream(source, codec)?);
    for (n, entry) in ar.entries()?.enumerate() {
        let mut entry = entry?;
        if n == seq {
            io::copy(&mut entry, w)?;
            return Ok(());
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "member not found in archive",
    ))
}
