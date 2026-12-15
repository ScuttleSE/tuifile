//! Read access to tar archives, plain or compressed.

use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};
use std::path::PathBuf;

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
    // The size of each earlier file. A hard link has the size of its target.
    let mut sizes: HashMap<PathBuf, u64> = HashMap::new();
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
        let size = if entry.header().entry_type() == EntryType::Link {
            link_target(&entry)
                .and_then(|t| sizes.get(&t).copied())
                .unwrap_or(0)
        } else {
            entry.size()
        };
        let resolved = entry.header().entry_type() != EntryType::Link
            || link_target(&entry).is_some_and(|t| sizes.contains_key(&t));
        if kind == EntryKind::File && resolved {
            sizes.insert(path.clone(), size);
        } else {
            sizes.remove(&path);
        }
        let header = entry.header();
        b.add(
            path,
            Info {
                kind,
                size,
                mtime: i64::try_from(header.mtime().unwrap_or(0)).unwrap_or(0),
                perm: header.mode().unwrap_or(0o644),
                link,
            },
            Loc::Seq(n),
        )?;
    }
    Ok(())
}

/// The normalized path of the target of a hard link.
fn link_target<R: Read>(entry: &tar::Entry<R>) -> Option<PathBuf> {
    entry.link_name_bytes().and_then(|l| normalize(&l))
}

/// Write the content of the member with the number `seq` to `w`.
///
/// A hard link has no content of its own. The function writes the
/// content of the earlier member that the link refers to. If the archive
/// has no such member, the function returns an error. A regular member
/// needs one scan of the archive. A hard link needs a second scan.
pub(crate) fn extract(
    source: &Source,
    codec: Codec,
    seq: usize,
    w: &mut dyn Write,
) -> io::Result<()> {
    let mut ar = tar::Archive::new(stream(source, codec)?);
    // The member with the content of each earlier file path.
    let mut data: HashMap<PathBuf, usize> = HashMap::new();
    let mut data_seq = None;
    for (n, entry) in ar.entries()?.enumerate() {
        let mut entry = entry?;
        let is_link = entry.header().entry_type() == EntryType::Link;
        if n == seq {
            if !is_link {
                io::copy(&mut entry, w)?;
                return Ok(());
            }
            let found = link_target(&entry).and_then(|t| data.get(&t).copied());
            let Some(found) = found else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the target of the hard link is not in the archive",
                ));
            };
            data_seq = Some(found);
            break;
        }
        let target = if is_link {
            link_target(&entry).and_then(|t| data.get(&t).copied())
        } else {
            Some(n)
        };
        let file = matches!(
            entry.header().entry_type(),
            EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse | EntryType::Link
        );
        if let Some(path) = normalize(&entry.path_bytes()) {
            match target {
                Some(t) if file => data.insert(path, t),
                _ => data.remove(&path),
            };
        }
    }
    let Some(data_seq) = data_seq else {
        return Err(not_found());
    };
    let mut ar = tar::Archive::new(stream(source, codec)?);
    for (n, entry) in ar.entries()?.enumerate() {
        let mut entry = entry?;
        if n == data_seq {
            io::copy(&mut entry, w)?;
            return Ok(());
        }
    }
    Err(not_found())
}

fn not_found() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "member not found in archive")
}
