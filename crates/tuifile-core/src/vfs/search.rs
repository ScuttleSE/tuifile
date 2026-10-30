//! The VFS of a result tab. It shows the results of a search.
//!
//! The name of each entry is the path relative to the start directory,
//! for example `src/main.rs`. Thus `location.join(name)` gives the real
//! path. A join or a parent of a result location is a local location.
//! The VFS keeps only the relative paths. A read of the list does not
//! walk the tree again. It reads the metadata of each result again and
//! drops the results that no longer exist.

use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use tokio::io::AsyncRead;
use tokio::sync::mpsc::{self, Receiver};

use super::local::make_entry;
use super::{LocalVfs, Vfs, VfsResult};
use crate::entry::Entry;

/// The state of the search of a result tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchState {
    /// The search runs.
    Searching,
    /// The search is complete.
    Done,
    /// The user stopped the search.
    Stopped,
}

impl SearchState {
    /// The text of the state for the panel title.
    pub fn label(self) -> &'static str {
        match self {
            SearchState::Searching => "searching…",
            SearchState::Done => "done",
            SearchState::Stopped => "stopped",
        }
    }
}

static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
struct Inner {
    hits: Vec<Box<OsStr>>,
    state: SearchState,
    errors: u64,
}

/// The results of one search. Each result tab of the search shares it.
pub struct SearchVfs {
    id: String,
    number: u64,
    start: PathBuf,
    names: String,
    text: String,
    stop: Arc<AtomicBool>,
    inner: Mutex<Inner>,
}

impl fmt::Debug for SearchVfs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchVfs")
            .field("id", &self.id)
            .field("start", &self.start)
            .finish_non_exhaustive()
    }
}

impl SearchVfs {
    /// Make the results of a new search in `start`. The state is
    /// [`SearchState::Searching`].
    pub fn new(start: impl Into<PathBuf>, names: &str, text: &str) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed) + 1;
        Self {
            id: format!("search:{number}"),
            number,
            start: start.into(),
            names: names.to_string(),
            text: text.to_string(),
            stop: Arc::new(AtomicBool::new(false)),
            inner: Mutex::new(Inner {
                hits: Vec::new(),
                state: SearchState::Searching,
                errors: 0,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number of the search. It is unique in the process.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The directory where the search starts.
    pub fn start(&self) -> &Path {
        &self.start
    }

    /// The name patterns of the search.
    pub fn names(&self) -> &str {
        &self.names
    }

    /// The text of the search.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The stop flag for the walk of the search.
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    /// Stop the search. The results stay.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The state of the search.
    pub fn state(&self) -> SearchState {
        self.lock().state
    }

    /// True while the search runs.
    pub fn is_running(&self) -> bool {
        self.state() == SearchState::Searching
    }

    /// The number of results.
    pub fn count(&self) -> usize {
        self.lock().hits.len()
    }

    /// The number of errors.
    pub fn errors(&self) -> u64 {
        self.lock().errors
    }

    /// Add the relative paths of new results.
    pub fn add_hits(&self, names: impl IntoIterator<Item = Box<OsStr>>) {
        self.lock().hits.extend(names);
    }

    /// Set the number of errors.
    pub fn set_errors(&self, errors: u64) {
        self.lock().errors = errors;
    }

    /// Record the end of the search.
    pub fn finish(&self, stopped: bool, errors: u64) {
        let mut inner = self.lock();
        inner.errors = errors;
        inner.state = if stopped {
            SearchState::Stopped
        } else {
            SearchState::Done
        };
    }

    /// A copy of the relative paths of all results. A path that shows
    /// two times, for example after a rename, shows one time.
    pub fn snapshot(&self) -> Vec<Box<OsStr>> {
        let inner = self.lock();
        let mut seen = std::collections::HashSet::with_capacity(inner.hits.len());
        inner
            .hits
            .iter()
            .filter(|n| seen.insert(&***n))
            .cloned()
            .collect()
    }

    /// The panel title, for example `Search: *.rs "main" in /src`.
    pub fn title(&self) -> String {
        let mut t = format!("Search: {}", self.names);
        if !self.text.is_empty() {
            t.push_str(&format!(" \"{}\"", self.text));
        }
        t.push_str(&format!(" in {}", self.start.display()));
        t
    }

    /// Read the metadata of all results again in a background thread.
    ///
    /// The function copies the list of results before it returns. Thus
    /// the read contains exactly the results that the VFS has now.
    /// Results that do not exist now do not show. The function does not
    /// walk the tree again.
    pub fn read_snapshot(&self, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>> {
        let names = self.snapshot();
        let start = self.start.clone();
        let batch_size = batch_size.max(1);
        let (tx, rx) = mpsc::channel(4);
        tokio::task::spawn_blocking(move || {
            for chunk in names.chunks(batch_size) {
                let batch: Vec<Entry> = chunk.iter().filter_map(|n| hit_entry(&start, n)).collect();
                if !batch.is_empty() && tx.blocking_send(Ok(batch)).is_err() {
                    return;
                }
            }
        });
        rx
    }
}

/// The path of `path` relative to `start`, for the name of a result.
/// Return `None` when `path` is not below `start`.
pub fn relative_name(start: &Path, path: &Path) -> Option<Box<OsStr>> {
    let rel = path.strip_prefix(start).ok()?;
    if rel.as_os_str().is_empty() {
        return None;
    }
    Some(rel.as_os_str().into())
}

/// Read the metadata of the result `rel` below `start`. The function
/// does not follow a link. Return `None` when the entry does not exist.
///
/// The name of the entry is `rel`. The entry is never hidden, because
/// the search already selected it.
pub fn hit_entry(start: &Path, rel: &OsStr) -> Option<Entry> {
    let full = start.join(rel);
    let meta = std::fs::symlink_metadata(&full).ok()?;
    Some(make_entry(rel.into(), &full, &meta).with_hidden(false))
}

#[async_trait]
impl Vfs for SearchVfs {
    fn id(&self) -> &str {
        &self.id
    }

    fn search(&self) -> Option<&SearchVfs> {
        Some(self)
    }

    fn is_local(&self) -> bool {
        true
    }

    fn read_dir(&self, path: &Path, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>> {
        if path == self.start {
            self.read_snapshot(batch_size)
        } else {
            LocalVfs.read_dir(path, batch_size)
        }
    }

    async fn metadata(&self, path: &Path) -> VfsResult<Entry> {
        LocalVfs.metadata(path).await
    }

    async fn open_read(&self, path: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
        LocalVfs.open_read(path).await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::location::Location;

    #[test]
    fn state_and_title() {
        let s = SearchVfs::new("/data", "*.txt", "needle");
        assert!(s.is_running());
        assert_eq!(s.title(), "Search: *.txt \"needle\" in /data");
        s.add_hits([Box::<OsStr>::from(OsStr::new("a/b.txt"))]);
        s.add_hits([Box::<OsStr>::from(OsStr::new("a/b.txt"))]);
        assert_eq!(s.snapshot().len(), 1);
        s.finish(true, 2);
        assert_eq!(s.state(), SearchState::Stopped);
        assert_eq!(s.errors(), 2);
        assert!(s.id().starts_with("search:"));
        assert_ne!(s.id(), SearchVfs::new("/data", "*", "").id());
    }

    #[test]
    fn relative_names() {
        let start = Path::new("/a/b");
        assert_eq!(
            relative_name(start, Path::new("/a/b/c/d.rs")).as_deref(),
            Some(OsStr::new("c/d.rs"))
        );
        assert_eq!(relative_name(start, Path::new("/a/b")), None);
        assert_eq!(relative_name(start, Path::new("/x/y")), None);
    }

    #[test]
    fn join_and_parent_are_local() {
        let s: Arc<dyn Vfs> = Arc::new(SearchVfs::new("/data", "*", ""));
        let loc = Location::new(s, "/data");
        assert!(loc.is_local());
        let child = loc.join("sub/x.txt");
        assert_eq!(child, Location::local("/data/sub/x.txt"));
        assert!(child.vfs.search().is_none());
        assert_eq!(loc.parent(), Some(Location::local("/data")));
        assert_ne!(loc, Location::local("/data"));
    }

    #[tokio::test]
    async fn snapshot_drops_missing_and_does_not_follow_links() {
        let dir = tempfile::tempdir().unwrap();
        let start = dir.path();
        std::fs::create_dir_all(start.join("sub")).unwrap();
        std::fs::write(start.join("sub/x.txt"), b"12345").unwrap();
        std::fs::write(start.join("gone.txt"), b"1").unwrap();
        std::os::unix::fs::symlink(start.join("sub"), start.join("link")).unwrap();
        let s = SearchVfs::new(start, "*", "");
        s.add_hits(
            ["sub/x.txt", "gone.txt", "link"]
                .iter()
                .map(|n| Box::<OsStr>::from(OsStr::new(n))),
        );
        std::fs::remove_file(start.join("gone.txt")).unwrap();
        std::fs::write(start.join("sub/x.txt"), b"1234567").unwrap();
        let mut rx = s.read_dir(start, 1);
        let mut all = Vec::new();
        while let Some(b) = rx.recv().await {
            all.extend(b.unwrap());
        }
        let names: Vec<_> = all.iter().map(|e| e.name().to_owned()).collect();
        assert_eq!(names, ["sub/x.txt", "link"]);
        assert_eq!(all[0].size(), 7);
        assert_eq!(all[1].kind(), crate::EntryKind::Symlink);
        assert!(all[1].is_dir_like());
    }
}
