//! Read access to 7z archives.

use std::io::{self, Read, Write};
use std::time::UNIX_EPOCH;

use sevenz_rust2::{Archive, BlockDecoder, Password};

use super::index::{Builder, Info, Loc, Source, kind_from_mode, normalize};
use crate::entry::EntryKind;

const UNIX_EXTENSION: u32 = 0x8000;

/// Add the members of a 7z archive to the builder. Return the parsed archive.
pub(crate) fn list(source: &Source, b: &mut Builder) -> Result<Archive, String> {
    let mut file = source.open();
    let archive = Archive::read(&mut file, &Password::empty()).map_err(|e| e.to_string())?;
    for (i, f) in archive.files.iter().enumerate() {
        if f.is_anti_item {
            continue;
        }
        let Some(path) = normalize(f.name().as_bytes()) else {
            continue;
        };
        let attr = f.windows_attributes;
        let unix = (f.has_windows_attributes && attr & UNIX_EXTENSION != 0).then_some(attr >> 16);
        let kind = match unix {
            Some(m) if m & 0o170000 != 0 => kind_from_mode(m),
            _ if f.is_directory => EntryKind::Dir,
            _ => EntryKind::File,
        };
        let perm = unix.map_or(if kind == EntryKind::Dir { 0o755 } else { 0o644 }, |m| {
            m & 0o7777
        });
        let mtime = if f.has_last_modified_date {
            std::time::SystemTime::from(f.last_modified_date)
                .duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|d| i64::try_from(d.as_secs()).ok())
                .unwrap_or(0)
        } else {
            0
        };
        b.add(
            path,
            Info {
                kind,
                size: f.size,
                mtime,
                perm,
                link: None,
            },
            Loc::SevenZ(i),
        )?;
    }
    Ok(archive)
}

/// Write the content of the file with the number `file_index` to `w`.
pub(crate) fn extract(
    source: &Source,
    archive: &Archive,
    file_index: usize,
    w: &mut dyn Write,
) -> io::Result<()> {
    let Some(Some(block)) = archive.stream_map.file_block_index.get(file_index).copied() else {
        return Ok(());
    };
    let password = Password::empty();
    let mut file = source.open();
    let target = archive.files.get(file_index).map(|f| f.name().to_string());
    let mut io_error: Option<io::Error> = None;
    let mut found = false;
    let start = archive.stream_map.block_first_file_index[block];
    let decoder = BlockDecoder::new(1, block, archive, &password, &mut file);
    let result = decoder.for_each_entries(&mut |entry, reader: &mut dyn Read| {
        let this = archive
            .files
            .get(start..)
            .and_then(|s| s.iter().position(|f| std::ptr::eq(f, entry)));
        let matches = match this {
            Some(p) => start + p == file_index,
            None => Some(entry.name()) == target.as_deref(),
        };
        if !matches {
            io::copy(reader, &mut io::sink())
                .map_err(|e| sevenz_rust2::Error::Other(e.to_string().into()))?;
            return Ok(true);
        }
        found = true;
        if let Err(e) = io::copy(reader, w) {
            let msg = e.to_string();
            io_error = Some(e);
            return Err(sevenz_rust2::Error::Other(msg.into()));
        }
        Ok(false)
    });
    if let Some(e) = io_error {
        return Err(e);
    }
    result.map_err(io::Error::other)?;
    if found {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "member not found in archive",
        ))
    }
}
