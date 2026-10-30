//! Lists of the entries of a directory or an archive.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use tuifile_core::archive::ArchiveVfs;
use tuifile_core::entry::Entry;
use tuifile_core::location::Location;
use tuifile_core::vfs::{DEFAULT_BATCH, Vfs};

use super::{Content, LoadError, Loaded, MAX_ARCHIVE_ENTRIES, MAX_DIR_NAMES, check, format_size};

/// One row of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    /// The path or the name.
    pub text: String,
    /// The size in bytes. A directory has no size.
    pub size: Option<u64>,
    /// True for a directory.
    pub is_dir: bool,
}

pub(super) async fn load_dir(
    location: &Location,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let mut rx = location.vfs.read_dir(&location.path, DEFAULT_BATCH);
    let mut entries: Vec<Entry> = Vec::new();
    while let Some(batch) = rx.recv().await {
        check(cancel)?;
        entries.extend(batch?);
    }
    let dirs = entries.iter().filter(|e| e.is_dir_like()).count();
    let files = entries.len() - dirs;
    let total: u64 = entries
        .iter()
        .filter(|e| !e.is_dir_like())
        .map(Entry::size)
        .sum();
    entries.sort_by(|a, b| {
        b.is_dir_like()
            .cmp(&a.is_dir_like())
            .then_with(|| a.name().cmp(b.name()))
    });
    let rows: Vec<ListRow> = entries
        .iter()
        .take(MAX_DIR_NAMES)
        .map(|e| ListRow {
            text: e.name().to_string_lossy().into_owned(),
            size: (!e.is_dir_like()).then(|| e.size()),
            is_dir: e.is_dir_like(),
        })
        .collect();
    let header = vec![format!(
        "{files} files, {dirs} directories, {} in the files",
        format_size(total)
    )];
    let note = (entries.len() > MAX_DIR_NAMES)
        .then(|| format!("The list shows the first {MAX_DIR_NAMES} names."));
    Ok(Loaded {
        kind: format!("directory, {files} files, {dirs} directories"),
        size: Some(total),
        note,
        bytes: Arc::new(Vec::new()),
        content: Content::List { header, rows },
    })
}

pub(super) async fn load_archive(
    location: &Location,
    format: &str,
    size: u64,
    cancel: &AtomicBool,
) -> Result<Loaded, LoadError> {
    let vfs: Arc<dyn Vfs> = Arc::new(ArchiveVfs::new(location.clone()));
    let mut stack = vec![PathBuf::from("/")];
    let mut rows: Vec<ListRow> = Vec::new();
    let mut truncated = false;
    'walk: while let Some(dir) = stack.pop() {
        let mut rx = vfs.read_dir(&dir, DEFAULT_BATCH);
        while let Some(batch) = rx.recv().await {
            check(cancel)?;
            for e in batch? {
                if rows.len() >= MAX_ARCHIVE_ENTRIES {
                    truncated = true;
                    break 'walk;
                }
                let full = dir.join(e.name());
                if e.is_dir_like() {
                    stack.push(full.clone());
                }
                rows.push(ListRow {
                    text: full.to_string_lossy().trim_start_matches('/').to_string(),
                    size: (!e.is_dir_like()).then(|| e.size()),
                    is_dir: e.is_dir_like(),
                });
            }
        }
    }
    rows.sort_by(|a, b| a.text.cmp(&b.text));
    let note =
        truncated.then(|| format!("The list shows the first {MAX_ARCHIVE_ENTRIES} entries."));
    Ok(Loaded {
        kind: format!("{format} archive, {} entries", rows.len()),
        size: Some(size),
        note,
        bytes: Arc::new(Vec::new()),
        content: Content::List {
            header: Vec::new(),
            rows,
        },
    })
}
