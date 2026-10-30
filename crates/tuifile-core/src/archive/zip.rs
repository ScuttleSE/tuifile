//! Read access to zip archives.

use std::io::{self, BufReader, Read, Write};

use super::index::{Builder, Info, Loc, Source, kind_from_mode, normalize};
use crate::entry::EntryKind;

fn open(source: &Source) -> Result<zip::ZipArchive<BufReader<super::index::PosFile>>, String> {
    zip::ZipArchive::new(BufReader::new(source.open())).map_err(|e| e.to_string())
}

fn mtime(t: Option<zip::DateTime>) -> i64 {
    let Some(t) = t else { return 0 };
    chrono::NaiveDate::from_ymd_opt(
        i32::from(t.year()),
        u32::from(t.month()),
        u32::from(t.day()),
    )
    .and_then(|d| {
        d.and_hms_opt(
            u32::from(t.hour()),
            u32::from(t.minute()),
            u32::from(t.second()),
        )
    })
    .map_or(0, |dt| dt.and_utc().timestamp())
}

/// Add the members of a zip archive to the builder.
pub(crate) fn list(source: &Source, b: &mut Builder) -> Result<(), String> {
    let mut zip = open(source)?;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        // A backslash separates names in zip archives of DOS. Treat it as `/`,
        // so that `..\..\x` is refused like `../../x`.
        let name: Vec<u8> = f
            .name_raw()
            .iter()
            .map(|&c| if c == b'\\' { b'/' } else { c })
            .collect();
        let Some(path) = normalize(&name) else {
            continue;
        };
        let mode = f.unix_mode();
        let kind = match mode {
            Some(m) if m & 0o170000 != 0 => kind_from_mode(m),
            _ if f.is_dir() => EntryKind::Dir,
            _ => EntryKind::File,
        };
        let perm = mode.map_or(if kind == EntryKind::Dir { 0o755 } else { 0o644 }, |m| {
            m & 0o7777
        });
        let size = f.size();
        let t = mtime(f.last_modified());
        let mut link = None;
        if kind == EntryKind::Symlink && size <= 4096 {
            drop(f);
            let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_ok() {
                link = Some(buf);
            }
        }
        let kind = if kind == EntryKind::Unknown {
            EntryKind::File
        } else {
            kind
        };
        b.add(
            path,
            Info {
                kind,
                size,
                mtime: t,
                perm,
                link,
            },
            Loc::Zip(i),
        )?;
    }
    Ok(())
}

/// Write the content of one member to `w`.
pub(crate) fn extract(source: &Source, index: usize, w: &mut dyn Write) -> io::Result<()> {
    let mut zip = zip::ZipArchive::new(BufReader::new(source.open())).map_err(io::Error::other)?;
    let mut f = zip.by_index(index).map_err(io::Error::other)?;
    io::copy(&mut f, w)?;
    Ok(())
}
