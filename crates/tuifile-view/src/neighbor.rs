//! The next file and the previous file in a directory.

use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use tuifile_core::entry::Entry;
use tuifile_core::location::Location;
use tuifile_core::sort::natural_cmp;
use tuifile_core::vfs::DEFAULT_BATCH;

/// The direction of a move in the directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Show the next file.
    Next,
    /// Show the previous file.
    Prev,
}

/// What the directory gives for a move.
#[derive(Debug, Clone)]
pub enum Found {
    /// The location of the other file.
    File(Location),
    /// The current file is the last file or the first file.
    Edge,
}

fn compare(a: &OsStr, b: &OsStr) -> Ordering {
    natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
}

/// Select the name of the other file.
///
/// The order is the order of the names. The function skips
/// directories. It skips hidden files, unless the current file is
/// hidden. It does not wrap at the ends. It returns `None` at an end.
pub fn pick(entries: &[Entry], current: &OsStr, step: Step) -> Option<OsString> {
    let show_hidden = current.to_string_lossy().starts_with('.');
    let mut names = entries
        .iter()
        .filter(|e| !e.is_dir_like() && (show_hidden || !e.is_hidden()))
        .map(Entry::name)
        .collect::<Vec<_>>();
    names.sort_by(|a, b| compare(a, b).then_with(|| a.cmp(b)));
    let order = |n: &&OsStr| compare(n, current).then_with(|| (*n).cmp(current));
    match step {
        Step::Next => names.iter().find(|n| order(n) == Ordering::Greater),
        Step::Prev => names.iter().rev().find(|n| order(n) == Ordering::Less),
    }
    .map(|n| (*n).to_os_string())
}

/// Read the directory of `current` and find the other file. Run this in
/// a background thread. It returns an error text when the directory
/// cannot be read.
pub async fn find(current: &Location, step: Step) -> Result<Found, String> {
    if current.vfs.search().is_some() {
        return Err("No directory for this file.".into());
    }
    let dir: PathBuf = current
        .path
        .parent()
        .map(PathBuf::from)
        .ok_or_else(|| "No directory for this file.".to_string())?;
    let name = current.path.file_name().unwrap_or_default();
    let mut rx = current.vfs.read_dir(&dir, DEFAULT_BATCH);
    let mut entries = Vec::new();
    while let Some(batch) = rx.recv().await {
        entries.extend(batch.map_err(|e| e.to_string())?);
    }
    Ok(match pick(&entries, name, step) {
        Some(n) => Found::File(Location::new(
            std::sync::Arc::clone(&current.vfs),
            dir.join(n),
        )),
        None => Found::Edge,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tuifile_core::entry::EntryKind;

    fn file(name: &str) -> Entry {
        Entry::new(
            OsString::from(name).into_boxed_os_str(),
            EntryKind::File,
            1,
            0,
            0,
            0o644,
        )
    }

    fn dir(name: &str) -> Entry {
        Entry::new(
            OsString::from(name).into_boxed_os_str(),
            EntryKind::Dir,
            0,
            0,
            0,
            0o755,
        )
    }

    fn pick_str(entries: &[Entry], cur: &str, step: Step) -> Option<String> {
        pick(entries, OsStr::new(cur), step).map(|n| n.to_string_lossy().into_owned())
    }

    #[test]
    fn next_and_previous_follow_the_name_order() {
        let e = [file("b10"), file("b2"), file("a"), file("c")];
        assert_eq!(pick_str(&e, "a", Step::Next).as_deref(), Some("b2"));
        assert_eq!(pick_str(&e, "b2", Step::Next).as_deref(), Some("b10"));
        assert_eq!(pick_str(&e, "b10", Step::Prev).as_deref(), Some("b2"));
        assert_eq!(pick_str(&e, "c", Step::Prev).as_deref(), Some("b10"));
    }

    #[test]
    fn no_wrap_at_the_edges() {
        let e = [file("a"), file("b")];
        assert_eq!(pick_str(&e, "b", Step::Next), None);
        assert_eq!(pick_str(&e, "a", Step::Prev), None);
        assert_eq!(pick_str(&[file("a")], "a", Step::Next), None);
        assert_eq!(pick_str(&[], "a", Step::Next), None);
    }

    #[test]
    fn directories_are_skipped() {
        let e = [file("a"), dir("b"), file("c")];
        assert_eq!(pick_str(&e, "a", Step::Next).as_deref(), Some("c"));
        assert_eq!(pick_str(&e, "c", Step::Prev).as_deref(), Some("a"));
    }

    #[test]
    fn hidden_files_are_skipped_for_a_visible_file() {
        let e = [file(".h"), file("a"), file(".i"), file("b")];
        assert_eq!(pick_str(&e, "a", Step::Next).as_deref(), Some("b"));
        assert_eq!(pick_str(&e, "b", Step::Prev).as_deref(), Some("a"));
        assert_eq!(pick_str(&e, "a", Step::Prev), None);
    }

    #[test]
    fn hidden_files_count_for_a_hidden_file() {
        let e = [file(".h"), file("a"), file(".i"), file("b")];
        let mut all: Vec<_> = Vec::new();
        let mut cur = ".h".to_string();
        while let Some(n) = pick_str(&e, &cur, Step::Next) {
            all.push(n.clone());
            cur = n;
        }
        assert_eq!(all, [".i", "a", "b"]);
    }

    #[test]
    fn a_current_name_that_is_not_in_the_list_still_works() {
        let e = [file("a"), file("c")];
        assert_eq!(pick_str(&e, "b", Step::Next).as_deref(), Some("c"));
        assert_eq!(pick_str(&e, "b", Step::Prev).as_deref(), Some("a"));
    }

    #[test]
    fn find_reads_the_directory() {
        let d = tempfile::tempdir().unwrap();
        for n in ["a.txt", "b.txt", ".hidden"] {
            std::fs::write(d.path().join(n), "x").unwrap();
        }
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let a = Location::local(d.path().join("a.txt"));
        let Found::File(next) = rt.block_on(find(&a, Step::Next)).unwrap() else {
            panic!("no file");
        };
        assert_eq!(next.path, d.path().join("b.txt"));
        assert!(matches!(
            rt.block_on(find(&next, Step::Next)).unwrap(),
            Found::Edge
        ));
        assert!(matches!(
            rt.block_on(find(&a, Step::Prev)).unwrap(),
            Found::Edge
        ));
    }
}
