//! The VFS of a result tab and of the stash.
//!
//! A result tab shows the results of a search. The name of each entry is
//! the path relative to the start directory, for example `src/main.rs`.
//! The start directory is a location in a VFS: local, an archive or a
//! server. Thus `location.join(name)` gives the real location in that
//! VFS. The parent of a result location is the start directory.
//!
//! The stash is a list of entries from different directories and from
//! different VFS types. The name of each entry is the full text of its
//! location, for example `/home/a/x.txt` or `sftp://h/srv/y`. A join
//! with this name gives the real location.
//!
//! The VFS keeps only the names and the locations. A read of the list
//! does not walk the tree again. It reads the metadata of each entry
//! again and drops the entries that no longer exist.

use std::collections::HashSet;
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
use crate::location::Location;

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

/// One entry of the list: its name in the panel and its real location.
#[derive(Debug, Clone)]
struct Item {
    name: Box<OsStr>,
    /// The real location. `None` gives `base.join(name)`.
    location: Option<Location>,
}

#[derive(Debug)]
struct Inner {
    items: Vec<Item>,
    state: SearchState,
    errors: u64,
}

/// The results of one search, or the stash. Each tab that shows the
/// list shares it.
pub struct SearchVfs {
    id: String,
    number: u64,
    base: Location,
    stash: bool,
    names: String,
    text: String,
    stop: Arc<AtomicBool>,
    inner: Mutex<Inner>,
}

impl fmt::Debug for SearchVfs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchVfs")
            .field("id", &self.id)
            .field("start", &self.base.path)
            .finish_non_exhaustive()
    }
}

impl SearchVfs {
    /// Make the results of a new search in the local directory `start`.
    /// The state is [`SearchState::Searching`].
    pub fn new(start: impl Into<PathBuf>, names: &str, text: &str) -> Self {
        Self::new_in(Location::local(start), names, text)
    }

    /// Make the results of a new search in `base`. The base can be in
    /// an archive or on a server.
    pub fn new_in(base: Location, names: &str, text: &str) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed) + 1;
        Self {
            id: format!("search:{number}"),
            number,
            base,
            stash: false,
            names: names.to_string(),
            text: text.to_string(),
            stop: Arc::new(AtomicBool::new(false)),
            inner: Mutex::new(Inner {
                items: Vec::new(),
                state: SearchState::Searching,
                errors: 0,
            }),
        }
    }

    /// Make an empty stash. The tab of the stash shows the path `home`.
    /// The state is [`SearchState::Done`].
    pub fn new_stash(home: impl Into<PathBuf>) -> Self {
        let s = Self::new_in(Location::local(home), "", "");
        s.lock().state = SearchState::Done;
        Self {
            id: format!("stash:{}", s.number),
            stash: true,
            ..s
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number of the list. It is unique in the process.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// True when the list is the stash.
    pub fn is_stash(&self) -> bool {
        self.stash
    }

    /// The directory where the search starts. For the stash, it is the
    /// path of the stash tab.
    pub fn start(&self) -> &Path {
        &self.base.path
    }

    /// The location where the search starts.
    pub fn base(&self) -> &Location {
        &self.base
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
        self.lock().items.len()
    }

    /// The number of errors.
    pub fn errors(&self) -> u64 {
        self.lock().errors
    }

    /// Add the relative paths of new results.
    pub fn add_hits(&self, names: impl IntoIterator<Item = Box<OsStr>>) {
        self.lock().items.extend(names.into_iter().map(|name| Item {
            name,
            location: None,
        }));
    }

    /// Add locations to the stash. A location that the stash has already
    /// does not go in two times. Return the names of the new entries.
    pub fn add_locations(&self, locations: impl IntoIterator<Item = Location>) -> Vec<Box<OsStr>> {
        let mut inner = self.lock();
        let mut seen: HashSet<Box<OsStr>> = inner.items.iter().map(|i| i.name.clone()).collect();
        let mut added = Vec::new();
        for location in locations {
            let name: Box<OsStr> = OsStr::new(&location.display()).into();
            if seen.insert(name.clone()) {
                added.push(name.clone());
                inner.items.push(Item {
                    name,
                    location: Some(location),
                });
            }
        }
        added
    }

    /// Remove the entries with these names from the list. The files do
    /// not change. Return the number of removed entries.
    pub fn remove(&self, names: &[&OsStr]) -> usize {
        let names: HashSet<&OsStr> = names.iter().copied().collect();
        let mut inner = self.lock();
        let before = inner.items.len();
        inner.items.retain(|i| !names.contains(&*i.name));
        before - inner.items.len()
    }

    /// The real location of the entry `name`.
    pub fn child(&self, name: &Path) -> Location {
        if self.stash
            && let Some(item) = self
                .lock()
                .items
                .iter()
                .find(|i| *i.name == *name.as_os_str())
            && let Some(l) = &item.location
        {
            return l.clone();
        }
        self.base.join(name)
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

    /// A copy of the names of all entries. A name that shows two times,
    /// for example after a rename, shows one time.
    pub fn snapshot(&self) -> Vec<Box<OsStr>> {
        self.items().into_iter().map(|i| i.name).collect()
    }

    fn items(&self) -> Vec<Item> {
        let inner = self.lock();
        let mut seen = HashSet::with_capacity(inner.items.len());
        inner
            .items
            .iter()
            .filter(|i| seen.insert(&*i.name))
            .cloned()
            .collect()
    }

    /// The panel title, for example `Search: *.rs "main" in /src`.
    pub fn title(&self) -> String {
        if self.stash {
            return "Stash".to_string();
        }
        let mut t = format!("Search: {}", self.names);
        if !self.text.is_empty() {
            t.push_str(&format!(" \"{}\"", self.text));
        }
        t.push_str(&format!(" in {}", self.base.display()));
        t
    }

    /// True when all entries are local. For a search, true when the
    /// start directory is local.
    fn all_local(&self) -> bool {
        if !self.stash {
            return self.base.is_local();
        }
        self.lock()
            .items
            .iter()
            .all(|i| i.location.as_ref().is_none_or(Location::is_local))
    }

    /// Read the metadata of all entries again in a background task.
    ///
    /// The function copies the list before it returns. Thus the read
    /// contains exactly the entries that the VFS has now. Entries that
    /// do not exist now do not show. The function does not walk the
    /// tree again.
    pub fn read_snapshot(&self, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>> {
        let items: Vec<(Box<OsStr>, Location)> = self
            .items()
            .into_iter()
            .map(|i| {
                let location = i.location.unwrap_or_else(|| self.base.join(&*i.name));
                (i.name, location)
            })
            .collect();
        let batch_size = batch_size.max(1);
        let (tx, rx) = mpsc::channel(4);
        tokio::spawn(async move {
            for chunk in items.chunks(batch_size) {
                let chunk = chunk.to_vec();
                let batch = if chunk.iter().all(|(_, l)| l.is_local()) {
                    tokio::task::spawn_blocking(move || {
                        chunk
                            .iter()
                            .filter_map(|(name, l)| local_entry(&l.path, name))
                            .collect()
                    })
                    .await
                    .unwrap_or_default()
                } else {
                    let mut batch = Vec::with_capacity(chunk.len());
                    for (name, l) in chunk {
                        if let Ok(e) = l.vfs.metadata(&l.path).await {
                            batch.push(e.with_name(name).with_hidden(false));
                        }
                    }
                    batch
                };
                if !batch.is_empty() && tx.send(Ok(batch)).await.is_err() {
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
    local_entry(&start.join(rel), rel)
}

fn local_entry(full: &Path, name: &OsStr) -> Option<Entry> {
    let meta = std::fs::symlink_metadata(full).ok()?;
    Some(make_entry(name.into(), full, &meta).with_hidden(false))
}

#[async_trait]
impl Vfs for SearchVfs {
    fn id(&self) -> &str {
        &self.id
    }

    fn search(&self) -> Option<&SearchVfs> {
        Some(self)
    }

    fn source(&self) -> Option<&Location> {
        if self.stash {
            None
        } else {
            self.base.vfs.source()
        }
    }

    fn is_local(&self) -> bool {
        self.all_local()
    }

    fn server(&self) -> Option<String> {
        if self.stash {
            None
        } else {
            self.base.vfs.server()
        }
    }

    fn url(&self) -> Option<String> {
        if self.stash {
            None
        } else {
            self.base.vfs.url()
        }
    }

    fn is_writable(&self) -> bool {
        if !self.stash {
            return self.base.vfs.is_writable();
        }
        self.all_local()
    }

    fn read_dir(&self, path: &Path, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>> {
        if self.stash || path == self.base.path {
            self.read_snapshot(batch_size)
        } else {
            self.base.vfs.read_dir(path, batch_size)
        }
    }

    async fn metadata(&self, path: &Path) -> VfsResult<Entry> {
        if self.stash {
            return LocalVfs.metadata(path).await;
        }
        self.base.vfs.metadata(path).await
    }

    async fn open_read(&self, path: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
        if self.stash {
            return LocalVfs.open_read(path).await;
        }
        self.base.vfs.open_read(path).await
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

    #[tokio::test]
    async fn stash_keeps_real_locations() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, b"123").unwrap();
        std::fs::create_dir(dir.path().join("d")).unwrap();
        let stash = Arc::new(SearchVfs::new_stash("/home/u"));
        assert!(stash.is_stash());
        assert_eq!(stash.title(), "Stash");
        assert_eq!(stash.state(), SearchState::Done);
        let added = stash.add_locations([
            Location::local(&a),
            Location::local(dir.path().join("d")),
            Location::local(&a),
        ]);
        assert_eq!(added.len(), 2);
        assert_eq!(stash.count(), 2);
        let vfs: Arc<dyn Vfs> = stash.clone();
        let loc = Location::new(vfs, "/home/u");
        assert!(loc.is_local());
        assert!(loc.vfs.is_writable());
        assert_eq!(loc.parent(), None);
        assert_eq!(loc.join(a.display().to_string()), Location::local(&a));
        let mut rx = loc.vfs.read_dir(&loc.path, 10);
        let mut all = Vec::new();
        while let Some(b) = rx.recv().await {
            all.extend(b.unwrap());
        }
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name(), a.as_os_str());
        assert_eq!(all[0].size(), 3);
        std::fs::remove_file(&a).unwrap();
        assert_eq!(stash.remove(&[added[1].as_ref()]), 1);
        let mut rx = loc.vfs.read_dir(&loc.path, 10);
        let mut all = Vec::new();
        while let Some(b) = rx.recv().await {
            all.extend(b.unwrap());
        }
        assert!(all.is_empty());
    }

    #[test]
    fn search_in_other_vfs_keeps_the_vfs() {
        let archive: Arc<dyn Vfs> = Arc::new(SearchVfs::new("/srv", "*", ""));
        // A search in a search VFS stands for a search in a VFS that is
        // not the local VFS.
        let base = Location::new(Arc::clone(&archive), "/srv");
        let s: Arc<dyn Vfs> = Arc::new(SearchVfs::new_in(base, "*", ""));
        let loc = Location::new(s, "/srv");
        assert_eq!(loc.parent().unwrap().vfs.id(), archive.id());
    }
}
