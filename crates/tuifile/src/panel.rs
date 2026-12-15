//! Panels and tabs. A tab holds one directory view.

use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use tokio::task::AbortHandle;
use tuifile_core::git::{DirStatusMap, GitStatus};
use tuifile_core::{
    Entry, Location, SortCache, SortKey, SortOrder, find::FuzzyFilter, sort_indices,
};

/// The number of a panel. The left panel is 0 and the right panel is 1.
pub type PanelId = usize;

/// The number of a tab. Each tab gets a different number. The number
/// does not change when the tab moves to another panel or position.
pub type TabId = u64;

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);

/// A tab with this number of entries or more sorts in a background task.
pub const SYNC_SORT_LIMIT: usize = 5_000;

/// One row of the list in a tab.
#[derive(Debug, Clone, Copy)]
pub enum Row<'a> {
    /// The row `..` that goes to the parent directory.
    Parent,
    /// A row for an entry.
    Entry(&'a Entry),
}

/// The count and the total size of a group of entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// The number of directories and links to directories.
    pub dirs: usize,
    /// The number of other entries.
    pub files: usize,
    /// The sum of the sizes of the files in bytes.
    pub bytes: u64,
}

impl Stats {
    fn add(&mut self, e: &Entry) {
        if e.is_dir_like() {
            self.dirs += 1;
        } else {
            self.files += 1;
            self.bytes += e.size();
        }
    }

    fn sub(&mut self, e: &Entry) {
        if e.is_dir_like() {
            self.dirs -= 1;
        } else {
            self.files -= 1;
            self.bytes -= e.size();
        }
    }

    /// The number of entries.
    pub fn count(&self) -> usize {
        self.dirs + self.files
    }
}

/// A request for a sort. [`SortJob::run`] does the work.
///
/// The job owns clones of the entries and of the cache. It can run in
/// any thread.
#[derive(Debug)]
pub struct SortJob {
    /// The generation of the read that the job belongs to.
    pub generation: u64,
    /// The number of the sort request.
    pub sort_seq: u64,
    entries: Arc<Vec<Entry>>,
    cache: Arc<SortCache>,
    order: SortOrder,
    show_hidden: bool,
}

impl SortJob {
    /// Sort and filter the entries. Return the visible entries as indices.
    ///
    /// The function drops its clones of the entries before it returns.
    pub fn run(self) -> Vec<u32> {
        build_view(&self.entries, &self.cache, self.order, self.show_hidden)
    }
}

/// The entries of `rows` that match the fuzzy `query`, in the order of `rows`.
fn filter_indices(entries: &[Entry], rows: &[u32], query: &str) -> Vec<u32> {
    let mut f = FuzzyFilter::new(query);
    rows.iter()
        .copied()
        .filter(|&i| f.matches(&entries[i as usize].name().to_string_lossy()))
        .collect()
}

fn build_view(
    entries: &[Entry],
    cache: &SortCache,
    order: SortOrder,
    show_hidden: bool,
) -> Vec<u32> {
    sort_indices(entries, cache, order)
        .into_iter()
        .filter(|&i| show_hidden || !entries[i as usize].is_hidden())
        .collect()
}

/// The last generation number. The numbers are unique in the process,
/// so that a number identifies one tab.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_generation() -> u64 {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

/// The result of [`Tab::fail_load`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadFail {
    /// The error belongs to an older read. The tab ignored it.
    Stale,
    /// The tab shows the error in its list.
    Shown,
    /// The new directory cannot be read. The tab stays in the old directory.
    Kept,
}

/// A directory that the tab reads but does not show yet.
#[derive(Debug)]
struct Incoming {
    location: Location,
    select: Option<OsString>,
    /// The index in the history for a move in the history. `None` for
    /// a new directory.
    history_pos: Option<usize>,
}

/// The new entries of a reload of the same directory. The tab shows
/// them only when the read and the sort are complete.
#[derive(Debug, Default)]
struct Staged {
    entries: Vec<Entry>,
    show_hidden: bool,
}

/// The new entries of a reload that a sort job sorts now.
#[derive(Debug)]
struct StagedSort {
    entries: Arc<Vec<Entry>>,
    cache: Arc<SortCache>,
    select: Option<OsString>,
    select_row: Option<usize>,
}

/// The largest number of directories in the history of a tab.
pub const HISTORY_MAX: usize = 100;

/// One directory view. The tab owns the entries and the order of the rows.
///
/// When the location has a parent, row 0 is the row `..`. The other rows
/// are the visible entries in sort order.
///
/// A tab with many entries sorts in a background task. The tab only
/// makes the [`SortJob`]. The caller runs it and gives the result to
/// [`Tab::apply_sort`]. Only one job runs at a time. A change during a
/// job makes the tab start one new job after the result arrives. Until
/// then the tab shows the old rows.
#[derive(Debug)]
pub struct Tab {
    id: TabId,
    location: Location,
    entries: Arc<Vec<Entry>>,
    cache: Arc<SortCache>,
    order: SortOrder,
    base: Vec<u32>,
    view: Vec<u32>,
    filter: String,
    filter_open: bool,
    cursor: usize,
    scroll: usize,
    loading: bool,
    error: Option<String>,
    generation: u64,
    abort: Option<AbortHandle>,
    select_name: Option<OsString>,
    /// The cursor row to use when `select_name` does not exist any more.
    select_row: Option<usize>,
    clear_pending: bool,
    incoming: Option<Incoming>,
    pending: Vec<Entry>,
    staged: Option<Staged>,
    staged_sort: Option<StagedSort>,
    sort_seq: u64,
    sort_in_flight: bool,
    sort_dirty: bool,
    job: Option<SortJob>,
    all_stats: Stats,
    hidden_stats: Stats,
    load_started: Option<Instant>,
    first_batch_seen: bool,
    marks: Vec<bool>,
    marked_stats: Stats,
    restore_marks: Option<HashSet<OsString>>,
    dir_sizes: HashMap<OsString, Option<u64>>,
    git: Option<(PathBuf, DirStatusMap)>,
    history: Vec<Location>,
    history_pos: usize,
    /// The directory and the name to select at the next refresh of that
    /// directory. A job that ends while the tab is not active sets it. A
    /// refresh starts a new read when the tab has the name.
    job_select: Option<(Location, OsString)>,
}

impl Tab {
    /// Make an empty tab for a location. The tab does not read the directory.
    pub fn new(location: Location) -> Self {
        let location_clone = location.clone();
        Self {
            id: NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed),
            location,
            entries: Arc::default(),
            cache: Arc::default(),
            order: SortOrder::default(),
            base: Vec::new(),
            view: Vec::new(),
            filter: String::new(),
            filter_open: false,
            cursor: 0,
            scroll: 0,
            loading: false,
            error: None,
            generation: 0,
            abort: None,
            select_name: None,
            select_row: None,
            clear_pending: false,
            incoming: None,
            pending: Vec::new(),
            staged: None,
            staged_sort: None,
            sort_seq: 0,
            sort_in_flight: false,
            sort_dirty: false,
            job: None,
            all_stats: Stats::default(),
            hidden_stats: Stats::default(),
            load_started: None,
            first_batch_seen: false,
            marks: Vec::new(),
            marked_stats: Stats::default(),
            restore_marks: None,
            dir_sizes: HashMap::new(),
            git: None,
            history: vec![location_clone],
            history_pos: 0,
            job_select: None,
        }
    }

    /// The number of the tab.
    pub fn id(&self) -> TabId {
        self.id
    }

    /// Keep a name to select at the next refresh of the tab, for a job
    /// in `location`. A read of another location drops the name.
    ///
    /// A read of the same location that runs also gets the name. That
    /// read can start before the job ends and not show the entry. Thus
    /// the tab keeps the name for the next refresh too.
    pub fn set_job_select(&mut self, location: &Location, name: OsString) {
        if self.loading && self.load_location() != location {
            self.job_select = None;
            return;
        }
        self.job_select = Some((location.clone(), name.clone()));
        if !self.loading {
            return;
        }
        if let Some(incoming) = &mut self.incoming {
            // A name that the user selected has priority.
            incoming.select.get_or_insert(name);
            return;
        }
        // The entry can be in the list already. A later batch can add it.
        if self.place_cursor(Some(name.clone()), false) {
            return;
        }
        if self.select_row.is_none() {
            self.select_row = Some(self.cursor);
        }
        self.select_name = Some(name);
    }

    /// Remove and return the name from [`Tab::set_job_select`].
    pub fn take_job_select(&mut self) -> Option<OsString> {
        let (location, name) = self.job_select.take()?;
        (location == self.location).then_some(name)
    }

    /// The Git status of the entry `name`. `None` when the status is not
    /// known: no result yet, no repository, or a result for another
    /// directory.
    pub fn git_status(&self, name: &OsStr) -> Option<GitStatus> {
        let (dir, map) = self.git.as_ref()?;
        (*dir == self.location.path).then(|| map.get(name))
    }

    /// True when the tab shows a directory of the local file system.
    /// A search tab, a stash, an archive and a remote tab give false.
    pub fn git_eligible(&self) -> bool {
        self.location.is_local() && self.location.vfs.search().is_none()
    }

    /// Store the Git status of the directory `dir`. `None` means that
    /// `dir` is not in a repository. Return false and drop the result
    /// when the tab is not eligible or shows another directory now.
    pub fn set_git(&mut self, dir: &Path, status: Option<DirStatusMap>) -> bool {
        if !self.git_eligible() || self.location.path != dir {
            return false;
        }
        self.git = status.map(|m| (dir.to_path_buf(), m));
        true
    }

    /// Forget the Git status.
    pub fn clear_git(&mut self) {
        self.git = None;
    }

    /// The calculated size of the directory `name`. `Some(None)` tells
    /// that the calculation runs.
    pub fn dir_size(&self, name: &OsStr) -> Option<Option<u64>> {
        self.dir_sizes.get(name).copied()
    }

    /// Record the calculated size of the directory `name`.
    pub fn set_dir_size(&mut self, name: OsString, size: Option<u64>) {
        self.dir_sizes.insert(name, size);
    }

    /// Forget the size of the directory `name`.
    pub fn clear_dir_size(&mut self, name: &OsStr) {
        self.dir_sizes.remove(name);
    }

    /// The count and the size of the marked entries.
    pub fn marked_stats(&self) -> Stats {
        self.marked_stats
    }

    /// True when the row has a mark. The row `..` never has a mark.
    pub fn is_marked(&self, index: usize) -> bool {
        self.entry_index(index)
            .is_some_and(|i| self.marks.get(i).copied().unwrap_or(false))
    }

    /// The marked entries in the order of the rows.
    pub fn marked_entries(&self) -> Vec<&Entry> {
        if self.marked_stats.count() == 0 {
            return Vec::new();
        }
        self.view
            .iter()
            .map(|&i| i as usize)
            .filter(|&i| self.marks[i])
            .map(|i| &self.entries[i])
            .collect()
    }

    /// All entries of the directory, also the entries that do not show.
    pub fn all_entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The entries for a command: the marked entries, or else the cursor entry.
    pub fn target_entries(&self) -> Vec<&Entry> {
        let marked = self.marked_entries();
        if marked.is_empty() {
            self.cursor_entry().into_iter().collect()
        } else {
            marked
        }
    }

    /// Set or remove the mark of the cursor entry. Then move the cursor down.
    pub fn toggle_mark_cursor(&mut self) {
        if let Some(i) = self.entry_index(self.cursor) {
            self.set_mark(i, !self.marks[i]);
        }
        self.move_cursor(1);
    }

    /// Set or remove the mark of the entry in row `index`. The cursor does not move.
    pub fn toggle_mark_at(&mut self, index: usize) {
        if let Some(i) = self.entry_index(index) {
            self.set_mark(i, !self.marks[i]);
        }
    }

    /// Set or remove the marks of the entries in the rows `from` to `to`.
    /// The order of `from` and `to` is not important. The cursor does not move.
    pub fn set_marks_between(&mut self, from: usize, to: usize, on: bool) {
        for row in from.min(to)..=from.max(to) {
            if let Some(i) = self.entry_index(row) {
                self.set_mark(i, on);
            }
        }
    }

    /// Invert the marks of all visible entries.
    pub fn invert_marks(&mut self) {
        for k in 0..self.view.len() {
            let i = self.view[k] as usize;
            self.set_mark(i, !self.marks[i]);
        }
    }

    /// Set (`on` is true) or remove the marks of the visible files with a
    /// name that `matches` accepts. Directories do not change. In a result
    /// tab, the name is the last component of the path.
    pub fn mark_matching(&mut self, on: bool, matches: impl Fn(&OsStr) -> bool) -> usize {
        let mut n = 0;
        for k in 0..self.view.len() {
            let i = self.view[k] as usize;
            let e = &self.entries[i];
            let name = std::path::Path::new(e.name())
                .file_name()
                .unwrap_or(e.name());
            if !e.is_dir_like() && matches(name) {
                self.set_mark(i, on);
                n += 1;
            }
        }
        n
    }

    /// Set (`on` is true) or remove the marks of all visible entries.
    pub fn mark_all(&mut self, on: bool) {
        for k in 0..self.view.len() {
            let i = self.view[k] as usize;
            self.set_mark(i, on);
        }
    }

    /// Remove all marks. Then mark the entries in `indices`, but only the
    /// entries that show. The numbers are indices in [`Tab::all_entries`].
    /// Return the number of marks that the tab set.
    pub fn replace_marks(&mut self, indices: &[usize]) -> usize {
        self.marks.fill(false);
        self.marked_stats = Stats::default();
        let mut want = vec![false; self.entries.len()];
        for &i in indices {
            if let Some(w) = want.get_mut(i) {
                *w = true;
            }
        }
        let mut n = 0;
        for k in 0..self.view.len() {
            let i = self.view[k] as usize;
            if want[i] {
                self.set_mark(i, true);
                n += 1;
            }
        }
        n
    }

    fn set_mark(&mut self, i: usize, on: bool) {
        if self.marks[i] == on {
            return;
        }
        self.marks[i] = on;
        if on {
            self.marked_stats.add(&self.entries[i]);
        } else {
            self.marked_stats.sub(&self.entries[i]);
        }
    }

    /// The index in `entries` of a row. The row `..` gives `None`.
    fn entry_index(&self, index: usize) -> Option<usize> {
        let offset = usize::from(self.has_parent());
        let k = index.checked_sub(offset)?;
        self.view.get(k).map(|&i| i as usize)
    }

    /// The location of the tab.
    pub fn location(&self) -> &Location {
        &self.location
    }

    /// The sort order of the tab.
    pub fn order(&self) -> SortOrder {
        self.order
    }

    /// Set the sort order. Call it before the first read.
    pub fn set_order(&mut self, order: SortOrder) {
        self.order = order;
    }

    /// The index of the cursor row.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The index of the first visible row.
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// True while the tab reads the directory.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// True while a sort job runs or waits to start.
    pub fn is_sorting(&self) -> bool {
        self.sort_in_flight || self.job.is_some()
    }

    /// The number of the last read. A compare uses it to find out that the
    /// directory did not change.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// True when the read and the sort are complete and all entries are in
    /// the list.
    pub fn is_settled(&self) -> bool {
        !self.loading && !self.is_sorting() && self.pending.is_empty() && self.error.is_none()
    }

    /// A shared copy of the entries. The copy does not copy the entries.
    pub fn entries_shared(&self) -> Arc<Vec<Entry>> {
        Arc::clone(&self.entries)
    }

    /// The text of the last read error, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The number of entries that the tab received, hidden entries included.
    pub fn entry_count(&self) -> usize {
        self.entries.len() + self.pending.len()
    }

    /// The count and the size of the entries that the tab shows.
    pub fn visible_stats(&self, show_hidden: bool) -> Stats {
        if show_hidden {
            self.all_stats
        } else {
            Stats {
                dirs: self.all_stats.dirs - self.hidden_stats.dirs,
                files: self.all_stats.files - self.hidden_stats.files,
                bytes: self.all_stats.bytes - self.hidden_stats.bytes,
            }
        }
    }

    /// True when the location has a parent. Then row 0 is `..`.
    pub fn has_parent(&self) -> bool {
        self.location.parent().is_some() || self.location.vfs.source().is_some()
    }

    /// The number of rows, the row `..` included.
    pub fn row_count(&self) -> usize {
        self.view.len() + usize::from(self.has_parent())
    }

    /// Get a row by its index.
    pub fn row(&self, index: usize) -> Option<Row<'_>> {
        let offset = usize::from(self.has_parent());
        if index < offset {
            return Some(Row::Parent);
        }
        let i = *self.view.get(index - offset)?;
        self.entries.get(i as usize).map(Row::Entry)
    }

    /// The entry under the cursor. The row `..` gives `None`.
    pub fn cursor_entry(&self) -> Option<&Entry> {
        match self.row(self.cursor)? {
            Row::Entry(e) => Some(e),
            Row::Parent => None,
        }
    }

    /// Start a new read of the directory.
    ///
    /// Stop the previous read. Return the new generation number. The task
    /// that reads must put the number in each message. The tab ignores
    /// messages with an older number. When `keep_old` is true, the tab
    /// keeps the old entries until the first new data arrives.
    pub fn begin_load(&mut self, keep_old: bool) -> u64 {
        self.cancel();
        self.generation = next_generation();
        self.loading = true;
        self.error = None;
        self.restore_marks = None;
        self.reset_sort_state();
        self.end_select();
        self.incoming = None;
        self.load_started = Some(Instant::now());
        self.first_batch_seen = false;
        self.staged = None;
        if keep_old {
            self.clear_pending = true;
        } else {
            self.clear_entries();
        }
        self.generation
    }

    /// Keep the handle of the task that reads. The tab stops it on a new read.
    pub fn set_abort(&mut self, handle: AbortHandle) {
        self.abort = Some(handle);
    }

    /// Start a read of another directory. Return the generation number.
    ///
    /// The tab keeps the old location, the old entries and the cursor
    /// until the first batch or the end of the read arrives. Then the
    /// tab changes to the new location and puts the cursor on `select`.
    /// When the read fails, the tab stays in the old directory. See
    /// [`Tab::fail_load`].
    pub fn begin_navigate(&mut self, location: Location, select: Option<OsString>) -> u64 {
        self.job_select = None;
        let generation = self.begin_load(true);
        self.incoming = Some(Incoming {
            location,
            select,
            history_pos: None,
        });
        generation
    }

    /// The directories of the history, the oldest first.
    pub fn history(&self) -> &[Location] {
        &self.history
    }

    /// The index of the current directory in the history.
    pub fn history_pos(&self) -> usize {
        self.history_pos
    }

    /// The newest location of the history that is in the local file
    /// system or in a local archive. The search starts at the current
    /// directory and goes back. Then it checks the forward part.
    /// `None` when the history has no such location.
    pub fn last_local(&self) -> Option<Location> {
        let pos = self.history_pos.min(self.history.len().saturating_sub(1));
        let (back, forward) = self.history.split_at((pos + 1).min(self.history.len()));
        back.iter()
            .rev()
            .chain(forward)
            .find(|l| l.local_anchor().is_local())
            .cloned()
    }

    /// Start a read of the directory with `index` in the history. Return
    /// the generation number, or `None` when the index is not valid or
    /// is the current directory.
    ///
    /// When the current directory is in the new directory, the cursor
    /// goes to the entry that contains it.
    pub fn begin_history(&mut self, index: usize) -> Option<u64> {
        if index == self.history_pos {
            return None;
        }
        let location = self.history.get(index)?.clone();
        let select = self
            .location
            .path
            .strip_prefix(&location.path)
            .ok()
            .and_then(|rest| rest.components().next())
            .map(|c| c.as_os_str().to_os_string());
        let generation = self.begin_load(true);
        self.incoming = Some(Incoming {
            location,
            select,
            history_pos: Some(index),
        });
        Some(generation)
    }

    /// Record a change of the directory in the history.
    fn record_history(&mut self, history_pos: Option<usize>) {
        if let Some(i) = history_pos {
            self.history_pos = i.min(self.history.len().saturating_sub(1));
            return;
        }
        if self
            .history
            .get(self.history_pos)
            .is_some_and(|l| *l == self.location)
        {
            return;
        }
        self.history.truncate(self.history_pos + 1);
        self.history.push(self.location.clone());
        if self.history.len() > HISTORY_MAX {
            self.history.remove(0);
        }
        self.history_pos = self.history.len() - 1;
    }

    /// Start a new read of the same directory. Return the generation number.
    ///
    /// The tab shows the old entries until the read and the sort are
    /// complete. Then it shows all new entries in one step. Thus the
    /// list does not change its order while the read runs.
    ///
    /// The tab puts the cursor on `select` when the entry exists.
    ///
    /// When a read of another directory runs and no batch arrived, the
    /// tab reads that directory again. Then it ignores `select`.
    pub fn reload(&mut self, select: Option<OsString>) -> u64 {
        if let Some(mut incoming) = self.incoming.take() {
            if incoming.location == self.location && incoming.select.is_none() {
                incoming.select = select;
            }
            let generation = self.begin_load(true);
            self.incoming = Some(incoming);
            return generation;
        }
        let row = self.cursor;
        let generation = self.begin_load(true);
        self.clear_pending = false;
        self.staged = Some(Staged::default());
        self.select_row = select.as_ref().map(|_| row);
        self.select_name = select;
        generation
    }

    /// The location that the current read uses.
    pub fn load_location(&self) -> &Location {
        self.incoming
            .as_ref()
            .map_or(&self.location, |i| &i.location)
    }

    /// Where the Open action goes. Return the location and the name to select.
    ///
    /// Only a directory or a link to a directory gives a target. The row
    /// `..` gives the parent.
    pub fn open_target(&self) -> Option<(Location, Option<OsString>)> {
        match self.row(self.cursor)? {
            Row::Parent => self.parent_target(),
            Row::Entry(e) if e.is_dir_like() => Some((self.location.join(e.name()), None)),
            Row::Entry(_) => None,
        }
    }

    /// Where the Parent action goes. The name to select is the current directory.
    ///
    /// In a result tab, the target is the start directory of the search.
    ///
    /// At the root of an archive, the target is the directory of the
    /// archive file. The name to select is the archive file.
    pub fn parent_target(&self) -> Option<(Location, Option<OsString>)> {
        if self.location.vfs.search().is_some() {
            return Some((self.location.parent()?, None));
        }
        let Some(parent) = self.location.parent() else {
            let source = self.location.vfs.source()?;
            let name = source.path.file_name().map(OsStr::to_os_string);
            return Some((source.parent()?, name));
        };
        let name = self.location.path.file_name().map(OsStr::to_os_string);
        Some((parent, name))
    }

    /// Add a batch of entries from the read with number `generation`.
    ///
    /// Return false and do nothing when the number is not the current one.
    /// While a sort job runs, the tab keeps the batch aside. The next
    /// job adds it.
    pub fn apply_batch(&mut self, generation: u64, batch: Vec<Entry>, show_hidden: bool) -> bool {
        if generation != self.generation {
            return false;
        }
        if let Some(staged) = &mut self.staged {
            staged.entries.extend(batch);
            staged.show_hidden = show_hidden;
            return true;
        }
        self.flush_clear();
        if !self.first_batch_seen {
            self.first_batch_seen = true;
            if let Some(t) = self.load_started {
                tracing::info!(
                    "first batch shown in {} ms: {}",
                    t.elapsed().as_millis(),
                    self.location.path.display()
                );
            }
        }
        if self.sort_in_flight {
            self.pending.extend(batch);
            self.sort_dirty = true;
        } else {
            self.append(batch);
            self.request_sort(show_hidden);
        }
        true
    }

    /// Mark the read with number `generation` as complete.
    ///
    /// Return false when the number is not the current one.
    pub fn finish_load(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        let staged = self.staged.take();
        self.flush_clear();
        self.loading = false;
        self.abort = None;
        if let Some(staged) = staged {
            self.finish_staged(staged);
        }
        // A sort that runs adds the last entries. It places the cursor.
        if !self.sort_in_flight {
            self.select_name = None;
            self.select_row = None;
        }
        self.restore_marks = None;
        if let Some(t) = self.load_started.take() {
            tracing::info!(
                "load complete {} entries in {} ms: {}",
                self.entry_count(),
                t.elapsed().as_millis(),
                self.location.path.display()
            );
        }
        true
    }

    /// Record a read error of the read with number `generation`.
    ///
    /// When the read was for another directory, the tab stays in the old
    /// directory and returns [`LoadFail::Kept`]. Otherwise the tab shows
    /// the error in its list.
    pub fn fail_load(&mut self, generation: u64, message: String) -> LoadFail {
        if generation != self.generation {
            return LoadFail::Stale;
        }
        if self.staged.take().is_some() {
            self.clear_pending = true;
        }
        self.loading = false;
        self.abort = None;
        self.load_started = None;
        self.restore_marks = None;
        if self.incoming.take().is_some() {
            self.clear_pending = false;
            return LoadFail::Kept;
        }
        self.flush_clear();
        self.select_name = None;
        self.select_row = None;
        self.error = Some(message);
        LoadFail::Shown
    }

    /// Ask for a new sort and a new set of visible rows.
    ///
    /// A small tab sorts at once. A large tab makes a [`SortJob`] for
    /// [`Tab::take_sort_job`]. The cursor stays on the same entry when
    /// the entry is visible.
    pub fn resort(&mut self, show_hidden: bool) {
        if !show_hidden && self.marked_stats.count() > 0 {
            for i in 0..self.entries.len() {
                if self.entries[i].is_hidden() {
                    self.set_mark(i, false);
                }
            }
        }
        self.request_sort(show_hidden);
    }

    /// Take the sort job that waits, if any. Run it in a background task.
    pub fn take_sort_job(&mut self) -> Option<SortJob> {
        self.job.take()
    }

    /// Use the result of a sort job.
    ///
    /// Return false when the generation or the number is not the current
    /// one. Then the tab ignores the result. The tab can make a new job
    /// after this call.
    pub fn apply_sort(
        &mut self,
        generation: u64,
        sort_seq: u64,
        view: Vec<u32>,
        show_hidden: bool,
    ) -> bool {
        if generation != self.generation || sort_seq != self.sort_seq || !self.sort_in_flight {
            // No sort or read can use the request when none runs.
            if !self.loading && !self.sort_in_flight {
                self.end_select();
            }
            return false;
        }
        self.sort_in_flight = false;
        if let Some(s) = self.staged_sort.take() {
            self.swap_in(s.entries, s.cache, view, s.select, s.select_row);
            if self.sort_dirty {
                self.sort_dirty = false;
                self.request_sort(show_hidden);
            }
            return true;
        }
        if !self.pending.is_empty() {
            debug_assert_eq!(Arc::strong_count(&self.entries), 1);
            let pending = std::mem::take(&mut self.pending);
            self.append(pending);
        }
        self.install_view(view);
        if self.sort_dirty {
            self.sort_dirty = false;
            self.request_sort(show_hidden);
        }
        if !self.loading && !self.sort_in_flight {
            self.select_name = None;
            self.select_row = None;
        }
        true
    }

    /// Run all waiting sort jobs in the calling thread.
    ///
    /// Tests and benchmarks use it. The program runs jobs in the
    /// background.
    pub fn run_sort_jobs(&mut self, show_hidden: bool) {
        while let Some(job) = self.take_sort_job() {
            let (generation, seq) = (job.generation, job.sort_seq);
            let view = job.run();
            self.apply_sort(generation, seq, view, show_hidden);
        }
    }

    /// Sort by `key`. The same key again toggles the direction.
    pub fn sort_by(&mut self, key: SortKey, show_hidden: bool) {
        if self.order.key == key {
            self.order.descending = !self.order.descending;
        } else {
            self.order = SortOrder {
                key,
                descending: false,
            };
        }
        self.request_sort(show_hidden);
    }

    /// Move the cursor by `delta` rows. The cursor stops at the first and last row.
    pub fn move_cursor(&mut self, delta: isize) {
        self.end_select();
        let last = self.row_count().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(last);
    }

    /// Move the cursor to row `index`. The cursor stops at the last row.
    pub fn set_cursor(&mut self, index: usize) {
        self.end_select();
        self.cursor = index.min(self.row_count().saturating_sub(1));
    }

    /// Scroll a list of `rows` rows by `delta` rows. The cursor moves
    /// only when it goes out of the visible rows.
    pub fn scroll_by(&mut self, delta: isize, rows: usize) {
        let rows = rows.max(1);
        let max = self.row_count().saturating_sub(rows);
        self.scroll = self.scroll.saturating_add_signed(delta).min(max);
        let last = self.scroll + rows - 1;
        let old = self.cursor;
        self.cursor = self.cursor.clamp(self.scroll, last);
        self.cursor = self.cursor.min(self.row_count().saturating_sub(1));
        if self.cursor != old {
            self.end_select();
        }
    }

    /// Move the cursor to the first row.
    pub fn cursor_home(&mut self) {
        self.end_select();
        self.cursor = 0;
    }

    /// Move the cursor to the last row.
    pub fn cursor_end(&mut self) {
        self.end_select();
        self.cursor = self.row_count().saturating_sub(1);
    }

    /// Change the scroll offset so that the cursor row is in a list of `rows` rows.
    pub fn fix_scroll(&mut self, rows: usize) {
        let rows = rows.max(1);
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + rows {
            self.scroll = self.cursor + 1 - rows;
        }
        self.scroll = self.scroll.min(self.row_count().saturating_sub(rows));
    }

    fn append(&mut self, batch: Vec<Entry>) {
        for e in &batch {
            self.all_stats.add(e);
            if e.is_hidden() {
                self.hidden_stats.add(e);
            }
        }
        Arc::make_mut(&mut self.cache).push_batch(&batch);
        for e in &batch {
            let on = self
                .restore_marks
                .as_ref()
                .is_some_and(|m| m.contains(e.name()));
            self.marks.push(on);
            if on {
                self.marked_stats.add(e);
            }
        }
        Arc::make_mut(&mut self.entries).extend(batch);
    }

    fn request_sort(&mut self, show_hidden: bool) {
        if self.sort_in_flight {
            self.sort_dirty = true;
            return;
        }
        if self.entries.len() < SYNC_SORT_LIMIT {
            let view = build_view(&self.entries, &self.cache, self.order, show_hidden);
            self.install_view(view);
            return;
        }
        self.sort_seq += 1;
        self.sort_in_flight = true;
        self.job = Some(SortJob {
            generation: self.generation,
            sort_seq: self.sort_seq,
            entries: Arc::clone(&self.entries),
            cache: Arc::clone(&self.cache),
            order: self.order,
            show_hidden,
        });
    }

    /// Replace the visible rows. Keep the cursor on the same entry.
    fn install_view(&mut self, view: Vec<u32>) {
        let on_parent = self.select_name.is_none() && self.cursor == 0 && self.has_parent();
        let keep = self
            .select_name
            .clone()
            .or_else(|| self.cursor_entry().map(|e| e.name().to_os_string()));
        self.base = view;
        self.view = if self.filter.trim().is_empty() {
            self.base.clone()
        } else {
            filter_indices(&self.entries, &self.base, &self.filter)
        };
        self.place_cursor(keep, on_parent);
    }

    /// The text of the quick filter. It is empty when no filter is active.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// True when the filter line is open. Then the filter gets the text keys.
    pub fn filter_open(&self) -> bool {
        self.filter_open
    }

    /// True when the tab has a filter text.
    pub fn has_filter(&self) -> bool {
        !self.filter.is_empty()
    }

    /// Open the filter line. The filter text stays.
    pub fn open_filter(&mut self) {
        self.filter_open = true;
    }

    /// Close the filter line. The filter stays.
    pub fn keep_filter(&mut self) {
        self.filter_open = false;
    }

    /// Remove the filter and close the filter line.
    pub fn clear_filter(&mut self) {
        self.filter_open = false;
        self.set_filter(String::new());
    }

    /// Add a character to the filter text.
    pub fn push_filter(&mut self, c: char) {
        let mut text = self.filter.clone();
        text.push(c);
        self.set_filter(text);
    }

    /// Remove the last character of the filter text.
    pub fn pop_filter(&mut self) {
        let mut text = self.filter.clone();
        text.pop();
        self.set_filter(text);
    }

    /// Change the filter text and compute the rows again.
    ///
    /// A longer text matches a subset of the old matches. Then only the
    /// rows that show are tested. The cursor stays on the same entry
    /// when the entry shows. Otherwise it goes to the first entry.
    fn set_filter(&mut self, text: String) {
        let narrower = !self.filter.trim().is_empty() && text.starts_with(&self.filter);
        let same = text == self.filter;
        let on_parent = self.cursor == 0 && self.has_parent();
        let keep = self.cursor_entry().map(|e| e.name().to_os_string());
        if same {
            return;
        }
        self.filter = text;
        self.view = if self.filter.trim().is_empty() {
            self.base.clone()
        } else if narrower {
            filter_indices(&self.entries, &self.view, &self.filter)
        } else {
            filter_indices(&self.entries, &self.base, &self.filter)
        };
        if !self.place_cursor(keep, on_parent) {
            self.cursor = usize::from(self.has_parent());
            self.clamp_cursor();
        }
    }

    /// Put the cursor on the entry `keep`, or on `..`. Return false when it is not possible.
    fn place_cursor(&mut self, keep: Option<OsString>, on_parent: bool) -> bool {
        let offset = usize::from(self.has_parent());
        let found = match (&keep, on_parent) {
            (Some(name), false) => self
                .view
                .iter()
                .position(|&i| self.entries[i as usize].name() == name.as_os_str()),
            _ => None,
        };
        let placed = match found {
            Some(pos) => {
                self.cursor = pos + offset;
                self.select_name = None;
                self.select_row = None;
                true
            }
            None if on_parent => {
                self.cursor = 0;
                true
            }
            None => {
                if let (Some(_), Some(row)) = (&self.select_name, self.select_row) {
                    self.cursor = row;
                }
                false
            }
        };
        self.clamp_cursor();
        placed
    }

    /// Remove the selection request. A cursor move of the user and a
    /// read or sort that cannot use the request any more call it.
    fn end_select(&mut self) {
        self.select_name = None;
        self.select_row = None;
        if let Some(s) = &mut self.staged_sort {
            s.select = None;
            s.select_row = None;
        }
    }

    fn clamp_cursor(&mut self) {
        self.cursor = self.cursor.min(self.row_count().saturating_sub(1));
    }

    fn reset_sort_state(&mut self) {
        self.sort_seq += 1;
        self.sort_in_flight = false;
        self.sort_dirty = false;
        self.job = None;
        self.pending.clear();
        self.staged_sort = None;
    }

    /// Sort the entries of a complete reload. A small list goes to the
    /// screen at once. A large list goes to the screen after its sort job.
    fn finish_staged(&mut self, staged: Staged) {
        let mut cache = SortCache::default();
        cache.push_batch(&staged.entries);
        let entries = Arc::new(staged.entries);
        let cache = Arc::new(cache);
        let select = self.select_name.take();
        let select_row = self.select_row.take();
        if entries.len() < SYNC_SORT_LIMIT {
            let view = build_view(&entries, &cache, self.order, staged.show_hidden);
            self.swap_in(entries, cache, view, select, select_row);
            return;
        }
        // A sort of the old entries can run. Its result is not necessary now.
        self.sort_seq += 1;
        self.sort_in_flight = true;
        self.sort_dirty = false;
        self.job = Some(SortJob {
            generation: self.generation,
            sort_seq: self.sort_seq,
            entries: Arc::clone(&entries),
            cache: Arc::clone(&cache),
            order: self.order,
            show_hidden: staged.show_hidden,
        });
        self.staged_sort = Some(StagedSort {
            entries,
            cache,
            select,
            select_row,
        });
    }

    /// Replace all entries with the sorted entries of a reload. The
    /// marks and the cursor stay on the same names when they exist.
    fn swap_in(
        &mut self,
        entries: Arc<Vec<Entry>>,
        cache: Arc<SortCache>,
        view: Vec<u32>,
        select: Option<OsString>,
        select_row: Option<usize>,
    ) {
        let on_parent = select.is_none() && self.cursor == 0 && self.has_parent();
        let keep = select.or_else(|| self.cursor_entry().map(|e| e.name().to_os_string()));
        // Use all entries: a quick filter can hide marked entries.
        let marked: HashSet<OsString> = self
            .entries
            .iter()
            .zip(&self.marks)
            .filter(|(_, on)| **on)
            .map(|(e, _)| e.name().to_os_string())
            .collect();
        self.all_stats = Stats::default();
        self.hidden_stats = Stats::default();
        self.marked_stats = Stats::default();
        self.marks.clear();
        for e in entries.iter() {
            self.all_stats.add(e);
            if e.is_hidden() {
                self.hidden_stats.add(e);
            }
            let on = marked.contains(e.name());
            self.marks.push(on);
            if on {
                self.marked_stats.add(e);
            }
        }
        self.entries = entries;
        self.cache = cache;
        self.base = view;
        self.view = if self.filter.trim().is_empty() {
            self.base.clone()
        } else {
            filter_indices(&self.entries, &self.base, &self.filter)
        };
        let row = select_row.unwrap_or(self.cursor);
        self.select_name = keep.clone().filter(|_| !on_parent);
        self.select_row = Some(row);
        self.place_cursor(keep, on_parent);
        self.select_name = None;
        self.select_row = None;
    }

    fn clear_entries(&mut self) {
        self.reset_sort_state();
        self.entries = Arc::default();
        self.cache = Arc::default();
        self.all_stats = Stats::default();
        self.hidden_stats = Stats::default();
        self.marks.clear();
        self.marked_stats = Stats::default();
        self.base.clear();
        self.view.clear();
        self.clamp_cursor();
    }

    fn flush_clear(&mut self) {
        if self.clear_pending {
            self.clear_pending = false;
            self.clear_entries();
        }
        if let Some(i) = self.incoming.take() {
            self.filter.clear();
            self.filter_open = false;
            self.location = i.location;
            self.dir_sizes.clear();
            self.select_name = i.select;
            self.select_row = None;
            self.cursor = 0;
            self.scroll = 0;
            self.record_history(i.history_pos);
        }
    }

    fn cancel(&mut self) {
        if let Some(h) = self.abort.take() {
            h.abort();
        }
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// One panel. It has one or more tabs. One tab is the active tab.
#[derive(Debug)]
pub struct Panel {
    tabs: Vec<Tab>,
    active: usize,
}

impl Panel {
    /// Make a panel with one tab for a location.
    pub fn new(location: Location) -> Self {
        Self {
            tabs: vec![Tab::new(location)],
            active: 0,
        }
    }

    /// The active tab of the panel.
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    /// The active tab of the panel, for change.
    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    /// All tabs, in the order of the tab bar.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    /// All tabs, for change.
    pub fn tabs_mut(&mut self) -> &mut [Tab] {
        &mut self.tabs
    }

    /// The index of the active tab.
    pub fn active_index(&self) -> usize {
        self.active
    }

    /// Add a tab after the active tab and make it the active tab.
    pub fn open_tab(&mut self, tab: Tab) {
        self.active += 1;
        self.tabs.insert(self.active, tab);
    }

    /// Close the active tab. The tab on the left becomes the active tab.
    /// Return false and do nothing when the panel has only one tab.
    pub fn close_tab(&mut self) -> bool {
        if self.tabs.len() < 2 {
            return false;
        }
        self.tabs.remove(self.active);
        self.active = self.active.saturating_sub(1);
        true
    }

    /// Make a tab the active tab. `delta` is the step: 1 for the next tab,
    /// -1 for the previous tab. The step wraps at the ends. Return false
    /// when the active tab does not change.
    pub fn cycle_tab(&mut self, delta: isize) -> bool {
        let n = self.tabs.len() as isize;
        let next = (self.active as isize + delta).rem_euclid(n) as usize;
        self.select_tab(next)
    }

    /// Make the tab with `index` the active tab. Return false when the
    /// index is not valid or the tab is already active.
    pub fn select_tab(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active {
            return false;
        }
        self.active = index;
        true
    }

    /// The tab that has the read or the sort with number `generation`.
    pub fn tab_by_generation(&mut self, generation: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.generation == generation)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use tuifile_core::EntryKind;

    #[test]
    fn panel_tabs() {
        let loc = |p: &str| Location::local(std::path::PathBuf::from(p));
        let mut p = Panel::new(loc("/a"));
        assert!(!p.close_tab());
        assert!(!p.cycle_tab(1));
        p.open_tab(Tab::new(loc("/b")));
        p.open_tab(Tab::new(loc("/c")));
        assert_eq!(p.active_index(), 2);
        assert!(p.cycle_tab(1));
        assert_eq!(p.active_index(), 0);
        assert!(p.cycle_tab(-1));
        assert_eq!(p.tab().location().path, std::path::Path::new("/c"));
        assert!(p.select_tab(1));
        assert!(p.close_tab());
        assert_eq!(p.active_index(), 0);
        assert_eq!(p.tabs().len(), 2);
        let g = p.tabs_mut()[1].begin_load(false);
        assert!(p.tab_by_generation(g).is_some());
        assert!(p.tab_by_generation(g + 1000).is_none());
    }

    fn file(name: &str, size: u64) -> Entry {
        Entry::new(
            Box::<OsStr>::from(OsStr::new(name)),
            EntryKind::File,
            size,
            0,
            0,
            0o644,
        )
    }

    fn dir(name: &str) -> Entry {
        Entry::new(
            Box::<OsStr>::from(OsStr::new(name)),
            EntryKind::Dir,
            0,
            0,
            0,
            0o755,
        )
    }

    fn tab_at(path: &str, entries: Vec<Entry>) -> Tab {
        let mut t = Tab::new(Location::local(path));
        let g = t.begin_load(false);
        assert!(t.apply_batch(g, entries, false));
        assert!(t.finish_load(g));
        t
    }

    fn cursor_name(t: &Tab) -> String {
        match t.row(t.cursor()) {
            Some(Row::Parent) => "..".into(),
            Some(Row::Entry(e)) => e.name().to_string_lossy().into_owned(),
            None => String::new(),
        }
    }

    fn sample() -> Vec<Entry> {
        vec![
            file("b.txt", 5),
            dir("sub"),
            file(".hidden", 1),
            file("a.txt", 9),
        ]
    }

    #[test]
    fn marks_toggle_invert_and_stats() {
        let mut t = tab_at("/x", sample());
        // Row 0 is `..`. It never gets a mark.
        t.toggle_mark_cursor();
        assert_eq!(t.marked_stats().count(), 0);
        assert_eq!(cursor_name(&t), "sub");
        t.toggle_mark_cursor();
        t.toggle_mark_cursor();
        assert!(t.is_marked(1) && t.is_marked(2) && !t.is_marked(3));
        let s = t.marked_stats();
        assert_eq!((s.dirs, s.files, s.bytes), (1, 1, 9));
        let names: Vec<_> = t.marked_entries().iter().map(|e| e.name()).collect();
        assert_eq!(names, ["sub", "a.txt"]);
        t.invert_marks();
        let names: Vec<_> = t.target_entries().iter().map(|e| e.name()).collect();
        assert_eq!(names, ["b.txt"]);
        t.mark_all(false);
        assert_eq!(t.marked_stats(), Stats::default());
        // Without marks, the command uses the cursor entry.
        let names: Vec<_> = t.target_entries().iter().map(|e| e.name()).collect();
        assert_eq!(names, ["b.txt"]);
        t.mark_all(true);
        assert_eq!(t.marked_stats().count(), 3);
    }

    #[test]
    fn marks_survive_sort_and_reload_but_not_navigation() {
        let mut t = tab_at("/x", sample());
        t.move_cursor(2);
        t.toggle_mark_cursor();
        assert_eq!(t.marked_entries()[0].name(), "a.txt");
        t.sort_by(SortKey::Size, false);
        assert_eq!(t.marked_entries()[0].name(), "a.txt");
        let g = t.reload(None);
        t.apply_batch(g, vec![file("a.txt", 9), file("new", 1)], false);
        t.finish_load(g);
        assert_eq!(t.marked_stats().count(), 1);
        assert_eq!(t.marked_entries()[0].name(), "a.txt");
        let g = t.begin_navigate(Location::local("/y"), None);
        t.apply_batch(g, vec![file("a.txt", 9)], false);
        assert_eq!(t.marked_stats().count(), 0);
    }

    #[test]
    fn mark_matching_skips_directories() {
        let mut t = tab_at("/", vec![file("a.txt", 1), file("b.md", 1), dir("c.txt")]);
        let n = t.mark_matching(true, |n| n.to_string_lossy().ends_with(".txt"));
        assert_eq!(n, 1);
        assert_eq!(t.marked_entries()[0].name(), "a.txt");
        t.mark_all(true);
        t.mark_matching(false, |_| true);
        assert_eq!(t.marked_entries()[0].name(), "c.txt");
    }

    #[test]
    fn hiding_entries_removes_their_marks() {
        let mut t = tab_at("/", sample());
        t.resort(true);
        t.mark_all(true);
        assert_eq!(t.marked_stats().count(), 4);
        t.resort(false);
        assert_eq!(t.marked_stats().count(), 3);
        assert!(t.marked_entries().iter().all(|e| !e.is_hidden()));
    }

    #[test]
    fn rows_have_parent_first() {
        let t = tab_at("/x/y", sample());
        assert_eq!(t.row_count(), 4);
        assert!(matches!(t.row(0), Some(Row::Parent)));
        assert_eq!(cursor_name(&t), "..");
        let t = tab_at("/", sample());
        assert_eq!(t.row_count(), 3);
        assert_eq!(cursor_name(&t), "sub");
    }

    #[test]
    fn cursor_clamps() {
        let mut t = tab_at("/x", sample());
        t.move_cursor(-5);
        assert_eq!(t.cursor(), 0);
        t.move_cursor(2);
        assert_eq!(cursor_name(&t), "a.txt");
        t.move_cursor(100);
        assert_eq!(t.cursor(), 3);
        assert_eq!(cursor_name(&t), "b.txt");
        t.cursor_home();
        assert_eq!(t.cursor(), 0);
        t.cursor_end();
        assert_eq!(t.cursor(), 3);
    }

    #[test]
    fn page_moves_and_scroll() {
        let entries: Vec<Entry> = (0..50).map(|i| file(&format!("f{i:02}"), 1)).collect();
        let mut t = tab_at("/x", entries);
        t.move_cursor(9);
        t.fix_scroll(10);
        assert_eq!(t.scroll(), 0);
        t.move_cursor(1);
        t.fix_scroll(10);
        assert_eq!(t.scroll(), 1);
        t.cursor_end();
        t.fix_scroll(10);
        assert_eq!(t.cursor(), 50);
        assert_eq!(t.scroll(), 41);
        t.move_cursor(-9);
        t.fix_scroll(10);
        assert_eq!(t.scroll(), 41);
        t.move_cursor(-1);
        t.fix_scroll(10);
        assert_eq!(t.scroll(), 40);
    }

    #[test]
    fn scroll_by_keeps_cursor_visible() {
        let entries: Vec<Entry> = (0..50).map(|i| file(&format!("f{i:02}"), 1)).collect();
        let mut t = tab_at("/x", entries);
        t.set_cursor(2);
        t.scroll_by(3, 10);
        assert_eq!((t.scroll(), t.cursor()), (3, 3));
        t.scroll_by(-100, 10);
        assert_eq!((t.scroll(), t.cursor()), (0, 3));
        t.scroll_by(100, 10);
        assert_eq!((t.scroll(), t.cursor()), (41, 41));
        t.set_cursor(500);
        assert_eq!(t.cursor(), 50);
        t.toggle_mark_at(5);
        assert!(t.is_marked(5));
        assert_eq!(t.cursor(), 50);
        t.toggle_mark_at(0);
        assert!(!t.is_marked(0));
        t.set_marks_between(8, 0, true);
        assert!((1..=8).all(|r| t.is_marked(r)));
        t.set_marks_between(3, 4, false);
        assert!(!t.is_marked(3) && !t.is_marked(4) && t.is_marked(5));
    }

    #[test]
    fn sort_toggle_and_dirs_first() {
        let mut t = tab_at("/", sample());
        assert_eq!(cursor_name(&t), "sub");
        t.sort_by(SortKey::Name, false);
        assert!(t.order().descending);
        assert_eq!(cursor_name(&t), "sub");
        assert!(matches!(t.row(0), Some(Row::Entry(e)) if e.name() == "sub"));
        assert!(matches!(t.row(1), Some(Row::Entry(e)) if e.name() == "b.txt"));
        t.sort_by(SortKey::Size, false);
        assert!(!t.order().descending);
        assert_eq!(t.order().key, SortKey::Size);
        assert!(matches!(t.row(1), Some(Row::Entry(e)) if e.name() == "b.txt"));
        t.sort_by(SortKey::Size, false);
        assert!(matches!(t.row(1), Some(Row::Entry(e)) if e.name() == "a.txt"));
    }

    #[test]
    fn hidden_toggle_keeps_cursor() {
        let mut t = tab_at("/", sample());
        assert_eq!(t.row_count(), 3);
        t.move_cursor(1);
        assert_eq!(cursor_name(&t), "a.txt");
        t.resort(true);
        assert_eq!(t.row_count(), 4);
        assert_eq!(cursor_name(&t), "a.txt");
        t.cursor_home();
        t.cursor_end();
        assert_eq!(cursor_name(&t), "b.txt");
        t.move_cursor(-2);
        assert_eq!(cursor_name(&t), ".hidden");
        t.resort(false);
        assert_eq!(t.row_count(), 3);
        assert!(t.cursor() < t.row_count());
    }

    #[test]
    fn cursor_stays_on_entry_across_batches() {
        let mut t = Tab::new(Location::local("/"));
        let g = t.begin_load(false);
        t.apply_batch(g, vec![file("m", 1)], false);
        assert_eq!(cursor_name(&t), "m");
        t.apply_batch(g, vec![file("a", 1), file("z", 1)], false);
        assert_eq!(cursor_name(&t), "m");
        assert_eq!(t.cursor(), 1);
    }

    #[test]
    fn parent_puts_cursor_on_previous_dir() {
        let mut t = tab_at("/x/y", vec![file("f", 1)]);
        let (loc, select) = t.parent_target().expect("has parent");
        assert_eq!(loc, Location::local("/x"));
        assert_eq!(select.as_deref(), Some(OsStr::new("y")));
        let g = t.begin_navigate(loc, select);
        t.apply_batch(g, vec![dir("a"), dir("y"), dir("z")], false);
        assert_eq!(cursor_name(&t), "y");
        t.apply_batch(g, vec![dir("b")], false);
        assert_eq!(cursor_name(&t), "y");
        t.finish_load(g);
        assert_eq!(cursor_name(&t), "y");
    }

    #[test]
    fn open_targets() {
        let mut t = tab_at("/x", sample());
        let (loc, _) = t.open_target().expect("parent");
        assert_eq!(loc, Location::local("/"));
        t.move_cursor(1);
        let (loc, sel) = t.open_target().expect("dir");
        assert_eq!(loc, Location::local("/x/sub"));
        assert!(sel.is_none());
        t.move_cursor(1);
        assert!(t.open_target().is_none());
        let root = tab_at("/", vec![]);
        assert!(root.parent_target().is_none());
    }

    #[test]
    fn result_tab_targets_and_marks() {
        let search: Arc<dyn tuifile_core::Vfs> =
            Arc::new(tuifile_core::SearchVfs::new("/x", "*", ""));
        let location = Location::new(search, "/x");
        let mut t = Tab::new(location.clone());
        let g = t.begin_load(false);
        t.apply_batch(
            g,
            vec![file("a/k.txt", 1), dir("b/sub"), file("b/k.rs", 2)],
            true,
        );
        t.finish_load(g);
        // `..` goes to the start directory. A directory result opens the
        // real directory.
        assert_eq!(t.parent_target(), Some((Location::local("/x"), None)));
        t.set_cursor(1);
        let (loc, _) = t.open_target().expect("dir");
        assert_eq!(loc, Location::local("/x/b/sub"));
        // A pattern compares the file name, not the path.
        assert_eq!(t.mark_matching(true, |n| n == "k.txt"), 1);
        // The history keeps the result location apart from the start
        // directory, which has the same path.
        let g = t.begin_navigate(Location::local("/x"), None);
        t.finish_load(g);
        assert_eq!(t.history(), [location, Location::local("/x")]);
    }

    #[test]
    fn stale_generation_is_ignored() {
        let mut t = Tab::new(Location::local("/"));
        let g1 = t.begin_load(false);
        let g2 = t.begin_load(false);
        assert_ne!(g1, g2);
        assert!(!t.apply_batch(g1, vec![file("old", 1)], false));
        assert!(!t.finish_load(g1));
        assert_eq!(t.fail_load(g1, "x".into()), LoadFail::Stale);
        assert_eq!(t.entry_count(), 0);
        assert!(t.is_loading());
        assert!(t.apply_batch(g2, vec![file("new", 1)], false));
        assert!(t.finish_load(g2));
        assert!(!t.is_loading());
        assert_eq!(t.entry_count(), 1);
    }

    #[test]
    fn keep_old_entries_until_first_batch() {
        let mut t = tab_at("/", vec![file("old", 1)]);
        let g = t.begin_load(true);
        assert_eq!(t.entry_count(), 1);
        t.apply_batch(g, vec![file("new", 1)], false);
        assert_eq!(t.entry_count(), 1);
        assert!(matches!(t.row(0), Some(Row::Entry(e)) if e.name() == "new"));
    }

    #[test]
    fn error_is_recorded() {
        let mut t = Tab::new(Location::local("/x"));
        let g = t.begin_load(false);
        assert_eq!(t.fail_load(g, "denied".into()), LoadFail::Shown);
        assert_eq!(t.error(), Some("denied"));
        assert!(!t.is_loading());
        t.begin_load(false);
        assert_eq!(t.error(), None);
    }

    fn many(n: usize) -> Vec<Entry> {
        (0..n)
            .map(|i| file(&format!("f{:05}", (i * 7919) % n), 1))
            .collect()
    }

    #[test]
    fn large_tab_sorts_in_background_and_coalesces() {
        let mut t = Tab::new(Location::local("/"));
        let g = t.begin_load(false);
        let all = many(20_000);
        let mut chunks = all.chunks(1024);
        // Batches that arrive while a job runs wait aside.
        let mut jobs = 0;
        while let Some(chunk) = chunks.next() {
            t.apply_batch(g, chunk.to_vec(), false);
            if let Some(job) = t.take_sort_job() {
                jobs += 1;
                // Two more batches arrive before the result.
                for c in chunks.by_ref().take(2) {
                    t.apply_batch(g, c.to_vec(), false);
                    assert!(t.take_sort_job().is_none());
                }
                let (jg, seq) = (job.generation, job.sort_seq);
                assert!(t.apply_sort(jg, seq, job.run(), false));
            }
            t.run_sort_jobs(false);
        }
        t.finish_load(g);
        t.run_sort_jobs(false);
        assert!(jobs > 0);
        assert!(!t.is_sorting());
        assert_eq!(t.row_count(), 20_000);
        let names: Vec<String> = (0..t.row_count())
            .map(|i| match t.row(i) {
                Some(Row::Entry(e)) => e.name().to_string_lossy().into_owned(),
                _ => unreachable!(),
            })
            .collect();
        assert!(names.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(t.visible_stats(false).files, 20_000);
    }

    #[test]
    fn selection_waits_for_a_pending_sort() {
        let all = many(6_000);
        let target = all[5_999].name().to_os_string();
        // `done_first`: the read ends before the result of the last sort.
        for done_first in [true, false] {
            let mut t = tab_at("/x", vec![file("f", 1)]);
            let g = t.begin_navigate(Location::local("/y"), Some(target.clone()));
            t.apply_batch(g, all[..5_000].to_vec(), false);
            let first = t.take_sort_job().expect("first job");
            // The last batch arrives while the first sort runs.
            t.apply_batch(g, all[5_000..].to_vec(), false);
            let (jg, seq) = (first.generation, first.sort_seq);
            assert!(t.apply_sort(jg, seq, first.run(), false));
            let last = t.take_sort_job().expect("last job");
            if done_first {
                assert!(t.finish_load(g));
            }
            let (jg, seq) = (last.generation, last.sort_seq);
            assert!(t.apply_sort(jg, seq, last.run(), false));
            if !done_first {
                assert!(t.finish_load(g));
            }
            assert!(!t.is_sorting());
            assert_eq!(
                t.cursor_entry().map(|e| e.name().to_os_string()),
                Some(target.clone()),
                "done_first = {done_first}"
            );
        }
    }

    #[test]
    fn user_move_ends_a_selection_request_after_a_dropped_sort() {
        let all = many(6_000);
        let target = all[5_999].name().to_os_string();
        let mut t = tab_at("/x", vec![file("f", 1)]);
        let g = t.begin_navigate(Location::local("/y"), Some(target));
        t.apply_batch(g, all[..5_000].to_vec(), false);
        let first = t.take_sort_job().expect("first job");
        t.apply_batch(g, all[5_000..].to_vec(), false);
        let (jg, seq) = (first.generation, first.sort_seq);
        let view = first.run();
        assert!(t.apply_sort(jg, seq, view.clone(), false));
        let last = t.take_sort_job().expect("last job");
        assert!(t.finish_load(g));
        // A stale result arrives after the end of the read.
        assert!(!t.apply_sort(jg, seq, view, false));
        t.set_cursor(3);
        let (jg, seq) = (last.generation, last.sort_seq);
        assert!(t.apply_sort(jg, seq, last.run(), false));
        assert_eq!(t.cursor(), 3);
        // A later sort keeps the cursor on the same entry.
        let name = t.cursor_entry().map(|e| e.name().to_os_string());
        t.sort_by(SortKey::Name, false);
        t.run_sort_jobs(false);
        t.sort_by(SortKey::Name, false);
        t.run_sort_jobs(false);
        assert_eq!(t.cursor_entry().map(|e| e.name().to_os_string()), name);
        assert!(t.select_name.is_none() && t.select_row.is_none());
    }

    #[test]
    fn scroll_without_a_cursor_move_keeps_the_selection_request() {
        let mut t = tab_at(
            "/x",
            (0..50).map(|i| file(&format!("f{i:02}"), 1)).collect(),
        );
        t.set_cursor(10);
        t.reload(Some("f40".into()));
        t.scroll_by(1, 30);
        assert_eq!(t.cursor(), 10);
        assert_eq!(t.select_name.as_deref(), Some(OsStr::new("f40")));
        t.scroll_by(10, 5);
        assert!(t.select_name.is_none());
    }

    #[test]
    fn reload_keeps_a_navigation_from_the_history() {
        let mut t = tab_at("/x", vec![file("f", 1)]);
        let g = t.begin_navigate(Location::local("/y"), None);
        t.apply_batch(g, vec![file("a", 1)], false);
        t.finish_load(g);
        let g = t.begin_history(0).expect("history");
        let g2 = t.reload(Some("f".into()));
        assert_ne!(g, g2);
        assert_eq!(t.load_location().path, Path::new("/x"));
        t.apply_batch(g2, vec![file("e", 1), file("f", 1)], false);
        t.finish_load(g2);
        assert_eq!(t.location().path, Path::new("/x"));
        assert_eq!(t.history_pos(), 0);
        assert_eq!(t.history().len(), 2);
        // A navigation to the same directory keeps the name of the reload.
        let g = t.begin_navigate(Location::local("/x"), None);
        let g2 = t.reload(Some("f".into()));
        assert_ne!(g, g2);
        t.apply_batch(g2, vec![file("e", 1), file("f", 1)], false);
        t.finish_load(g2);
        assert_eq!(
            t.cursor_entry().map(|e| e.name().to_os_string()),
            Some("f".into())
        );
    }

    #[test]
    fn user_move_ends_the_selection_of_a_staged_sort() {
        for moved in [true, false] {
            let all = many(6_000);
            let mut t = Tab::new(Location::local("/x"));
            let g = t.begin_load(false);
            t.apply_batch(g, all.clone(), false);
            t.finish_load(g);
            t.run_sort_jobs(false);
            t.set_cursor(10);
            let name = |t: &Tab| t.cursor_entry().map(|e| e.name().to_os_string());
            let first = name(&t);
            let g = t.reload(first.clone());
            t.apply_batch(g, all, false);
            t.resort(false);
            let old = t.take_sort_job().expect("old job");
            assert!(t.finish_load(g));
            let staged = t.take_sort_job().expect("staged job");
            let (jg, seq) = (old.generation, old.sort_seq);
            assert!(!t.apply_sort(jg, seq, old.run(), false));
            let want = if moved {
                t.move_cursor(1);
                name(&t)
            } else {
                first.clone()
            };
            let (jg, seq) = (staged.generation, staged.sort_seq);
            assert!(t.apply_sort(jg, seq, staged.run(), false));
            assert_eq!(name(&t), want, "moved = {moved}");
        }
    }

    #[test]
    fn stale_sort_result_is_ignored() {
        let mut t = Tab::new(Location::local("/"));
        let g = t.begin_load(false);
        t.apply_batch(g, many(6_000), false);
        let job = t.take_sort_job().expect("job");
        let (jg, seq) = (job.generation, job.sort_seq);
        let view = job.run();
        // A new read makes the result stale.
        let g2 = t.begin_load(false);
        assert!(!t.apply_sort(jg, seq, view.clone(), false));
        assert_eq!(t.entry_count(), 0);
        t.apply_batch(g2, many(6_000), false);
        let job = t.take_sort_job().expect("job");
        // A wrong sort number is also stale.
        assert!(!t.apply_sort(g2, job.sort_seq + 1, view, false));
        t.apply_sort(g2, job.sort_seq, job.run(), false);
        assert_eq!(t.row_count(), 6_000 + usize::from(t.has_parent()));
    }

    #[test]
    fn sort_key_change_during_job_runs_again() {
        let mut t = Tab::new(Location::local("/"));
        let g = t.begin_load(false);
        t.apply_batch(g, many(6_000), false);
        let job = t.take_sort_job().expect("job");
        t.sort_by(SortKey::Size, false);
        assert!(t.take_sort_job().is_none());
        let (jg, seq) = (job.generation, job.sort_seq);
        t.apply_sort(jg, seq, job.run(), false);
        let again = t.take_sort_job().expect("second job");
        assert_eq!(again.sort_seq, seq + 1);
    }

    #[test]
    fn navigation_keeps_old_directory_until_first_batch() {
        let mut t = tab_at("/x/y", vec![file("f", 1), file("g", 1)]);
        t.move_cursor(2);
        let g = t.begin_navigate(Location::local("/x/z"), Some("q".into()));
        assert_eq!(t.location(), &Location::local("/x/y"));
        assert_eq!(t.load_location(), &Location::local("/x/z"));
        assert_eq!(cursor_name(&t), "g");
        assert!(!t.apply_batch(g - 1, vec![dir("stale")], false));
        assert_eq!(t.location(), &Location::local("/x/y"));
        assert!(t.apply_batch(g, vec![dir("p"), dir("q")], false));
        assert_eq!(t.location(), &Location::local("/x/z"));
        assert_eq!(t.load_location(), &Location::local("/x/z"));
        assert_eq!(t.entry_count(), 2);
        assert_eq!(cursor_name(&t), "q");
    }

    #[test]
    fn navigation_to_empty_directory_switches_on_done() {
        let mut t = tab_at("/x/y", vec![file("f", 1)]);
        let g = t.begin_navigate(Location::local("/x/z"), None);
        assert!(t.finish_load(g));
        assert_eq!(t.location(), &Location::local("/x/z"));
        assert_eq!(t.entry_count(), 0);
    }

    #[test]
    fn failed_navigation_keeps_old_directory() {
        let mut t = tab_at("/x/y", vec![file("f", 1), file("g", 1)]);
        t.move_cursor(2);
        let g = t.begin_navigate(Location::local("/x/z"), Some("q".into()));
        assert_eq!(t.fail_load(g, "denied".into()), LoadFail::Kept);
        assert_eq!(t.location(), &Location::local("/x/y"));
        assert_eq!(t.load_location(), &Location::local("/x/y"));
        assert_eq!(t.error(), None);
        assert!(!t.is_loading());
        assert_eq!(t.entry_count(), 2);
        assert_eq!(cursor_name(&t), "g");
        // The pending cursor name of the failed read does not stay.
        t.resort(false);
        assert_eq!(cursor_name(&t), "g");
    }

    fn names(t: &Tab) -> Vec<String> {
        (0..t.row_count())
            .map(|i| match t.row(i) {
                Some(Row::Parent) => "..".to_string(),
                Some(Row::Entry(e)) => e.name().to_string_lossy().into_owned(),
                None => String::new(),
            })
            .collect()
    }

    fn type_filter(t: &mut Tab, text: &str) {
        t.open_filter();
        for c in text.chars() {
            t.push_filter(c);
        }
    }

    #[test]
    fn filter_shows_matches_in_sort_order_and_keeps_parent() {
        let mut t = tab_at(
            "/x",
            vec![file("b.txt", 1), file("a.md", 1), file("ab.txt", 1)],
        );
        assert_eq!(names(&t), ["..", "a.md", "ab.txt", "b.txt"]);
        type_filter(&mut t, "txt");
        assert_eq!(names(&t), ["..", "ab.txt", "b.txt"]);
        assert!(t.filter_open() && t.has_filter());
        t.pop_filter();
        t.pop_filter();
        t.pop_filter();
        assert_eq!(names(&t), ["..", "a.md", "ab.txt", "b.txt"]);
        type_filter(&mut t, "zzz");
        assert_eq!(names(&t), [".."]);
        t.clear_filter();
        assert!(!t.filter_open() && !t.has_filter());
        assert_eq!(t.row_count(), 4);
    }

    #[test]
    fn filter_keeps_cursor_entry_or_goes_to_first_entry() {
        let mut t = tab_at(
            "/x",
            vec![file("a.md", 1), file("b.txt", 1), file("c.txt", 1)],
        );
        t.set_cursor(3);
        assert_eq!(cursor_name(&t), "c.txt");
        type_filter(&mut t, "t");
        assert_eq!(cursor_name(&t), "c.txt");
        t.push_filter('x');
        t.push_filter('t');
        assert_eq!(cursor_name(&t), "c.txt");
        t.clear_filter();
        t.set_cursor(1);
        type_filter(&mut t, "c.t");
        assert_eq!(names(&t), ["..", "c.txt"]);
        assert_eq!(cursor_name(&t), "c.txt");
        t.clear_filter();
        t.set_cursor(1);
        assert_eq!(cursor_name(&t), "a.md");
        type_filter(&mut t, "txt");
        assert_eq!(cursor_name(&t), "b.txt");
        t.clear_filter();
        assert_eq!(cursor_name(&t), "b.txt");
    }

    #[test]
    fn filter_stays_on_reload_and_sort_and_clears_on_navigation() {
        let mut t = tab_at("/x", sample());
        type_filter(&mut t, "txt");
        t.keep_filter();
        assert_eq!(names(&t), ["..", "a.txt", "b.txt"]);
        t.sort_by(SortKey::Size, false);
        assert_eq!(names(&t), ["..", "b.txt", "a.txt"]);
        let g = t.reload(None);
        t.apply_batch(
            g,
            vec![file("a.txt", 9), file("c.txt", 1), file("d.md", 1)],
            false,
        );
        t.finish_load(g);
        assert_eq!(t.filter(), "txt");
        assert_eq!(names(&t), ["..", "c.txt", "a.txt"]);
        let g = t.begin_navigate(Location::local("/y"), None);
        t.apply_batch(g, vec![file("q.md", 1), file("r.txt", 1)], false);
        assert_eq!(t.filter(), "");
        assert!(!t.filter_open());
        assert_eq!(names(&t), ["..", "q.md", "r.txt"]);
    }

    #[test]
    fn job_select_during_a_read_of_the_same_directory() {
        let loc = Location::local("/x");
        // The job ends after the last batch and before the end of the read.
        let mut t = Tab::new(loc.clone());
        let g = t.begin_load(false);
        t.apply_batch(g, vec![file("a", 1), file("b", 1)], false);
        t.set_job_select(&loc, "b".into());
        t.finish_load(g);
        assert_eq!(cursor_name(&t), "b");
        // A name that the user selected has priority.
        let mut t = tab_at("/y", vec![file("a", 1)]);
        let g = t.begin_navigate(loc.clone(), Some("a".into()));
        t.set_job_select(&loc, "b".into());
        t.apply_batch(g, vec![file("a", 1), file("b", 1)], false);
        t.finish_load(g);
        assert_eq!(cursor_name(&t), "a");
    }

    #[test]
    fn reload_keeps_marks_that_a_filter_hides() {
        let entries = || vec![file("a.txt", 1), file("b.md", 2)];
        let mut t = tab_at("/x", entries());
        t.mark_all(true);
        type_filter(&mut t, "md");
        t.keep_filter();
        assert_eq!(names(&t), ["..", "b.md"]);
        let g = t.reload(None);
        t.apply_batch(g, entries(), false);
        t.finish_load(g);
        assert_eq!(t.marked_stats().count(), 2);
        t.clear_filter();
        let marked: Vec<_> = t.marked_entries().iter().map(|e| e.name()).collect();
        assert_eq!(marked, ["a.txt", "b.md"]);
        assert_eq!(t.marked_stats().bytes, 3);
    }

    #[test]
    fn reload_without_the_cursor_entry_keeps_the_row() {
        let mut t = tab_at("/x", vec![file("a", 1), file("b", 1), file("c", 1)]);
        t.set_cursor(2);
        assert_eq!(cursor_name(&t), "b");
        let g = t.reload(Some("b".into()));
        t.apply_batch(g, vec![file("a", 1), file("c", 1)], false);
        t.finish_load(g);
        assert_eq!(cursor_name(&t), "c");

        let g = t.reload(Some("c".into()));
        t.apply_batch(g, vec![file("a", 1)], false);
        t.finish_load(g);
        assert_eq!(cursor_name(&t), "a");
    }

    #[test]
    fn reload_shows_the_new_entries_in_one_step() {
        let mut t = tab_at("/x", vec![file("a", 1), file("c", 1)]);
        t.set_cursor(2);
        t.toggle_mark_cursor();
        t.set_cursor(2);
        let g = t.reload(None);
        assert!(t.apply_batch(g, vec![file("d", 1), file("c", 1)], false));
        assert!(t.apply_batch(g, vec![file("b", 1)], false));
        // The old list stays until the read is complete.
        assert_eq!(names(&t), ["..", "a", "c"]);
        assert_eq!(cursor_name(&t), "c");
        t.finish_load(g);
        assert_eq!(names(&t), ["..", "b", "c", "d"]);
        assert_eq!(cursor_name(&t), "c");
        let marked: Vec<_> = t.marked_entries().iter().map(|e| e.name()).collect();
        assert_eq!(marked, ["c"]);
        assert_eq!(t.entry_count(), 3);
    }

    #[test]
    fn large_reload_shows_the_new_entries_after_the_sort() {
        let mut t = Tab::new(Location::local("/"));
        let g = t.begin_load(false);
        t.apply_batch(g, many(SYNC_SORT_LIMIT + 10), false);
        t.finish_load(g);
        t.run_sort_jobs(false);
        t.set_cursor(5);
        let name = cursor_name(&t);
        let g = t.reload(None);
        t.apply_batch(g, many(SYNC_SORT_LIMIT + 20), false);
        assert!(t.take_sort_job().is_none());
        assert_eq!(t.entry_count(), SYNC_SORT_LIMIT + 10);
        t.finish_load(g);
        // The old list stays until the sort job is complete.
        assert_eq!(t.entry_count(), SYNC_SORT_LIMIT + 10);
        t.run_sort_jobs(false);
        assert_eq!(t.entry_count(), SYNC_SORT_LIMIT + 20);
        assert_eq!(cursor_name(&t), name);
        assert!(!t.is_sorting());
    }

    #[test]
    fn failed_reload_drops_the_staged_entries() {
        let mut t = tab_at("/x", vec![file("a", 1)]);
        let g = t.reload(None);
        t.apply_batch(g, vec![file("z", 1)], false);
        assert_eq!(t.fail_load(g, "denied".into()), LoadFail::Shown);
        assert_eq!(t.entry_count(), 0);
        let g = t.reload(None);
        t.apply_batch(g, vec![file("a", 1)], false);
        t.finish_load(g);
        assert_eq!(names(&t), ["..", "a"]);
    }

    #[test]
    fn failed_navigation_keeps_the_filter() {
        let mut t = tab_at("/x/y", vec![file("f", 1), file("g", 1)]);
        type_filter(&mut t, "g");
        let g = t.begin_navigate(Location::local("/x/z"), None);
        assert_eq!(t.fail_load(g, "denied".into()), LoadFail::Kept);
        assert_eq!(t.filter(), "g");
        assert_eq!(names(&t), ["..", "g"]);
    }

    #[test]
    fn replace_marks_removes_old_marks_and_skips_hidden_rows() {
        let mut t = tab_at(
            "/x",
            vec![file("a.txt", 1), file("b.txt", 2), file("c.md", 4)],
        );
        t.mark_all(true);
        assert_eq!(t.marked_stats().count(), 3);
        type_filter(&mut t, "txt");
        t.keep_filter();
        // The indices are the indices in `all_entries`.
        let c = t.all_entries().iter().position(|e| e.name() == "c.md");
        let b = t.all_entries().iter().position(|e| e.name() == "b.txt");
        let set = t.replace_marks(&[c.unwrap(), b.unwrap(), 99]);
        assert_eq!(set, 1);
        assert_eq!(t.marked_stats().count(), 1);
        t.clear_filter();
        let names: Vec<_> = t
            .marked_entries()
            .iter()
            .map(|e| e.name().to_owned())
            .collect();
        assert_eq!(names, ["b.txt"]);
        assert_eq!(t.replace_marks(&[]), 0);
        assert_eq!(t.marked_stats().count(), 0);
    }

    #[test]
    fn marks_apply_only_to_shown_entries() {
        let mut t = tab_at(
            "/x",
            vec![
                file("a.txt", 1),
                file("b.txt", 2),
                file("c.md", 4),
                dir("d"),
            ],
        );
        type_filter(&mut t, "txt");
        t.keep_filter();
        t.mark_all(true);
        assert_eq!(t.marked_stats().count(), 2);
        t.invert_marks();
        assert_eq!(t.marked_stats().count(), 0);
        t.mark_matching(true, |_| true);
        assert_eq!(t.marked_stats().count(), 2);
        t.mark_all(false);
        assert_eq!(t.marked_stats().count(), 0);
        t.clear_filter();
        assert_eq!(t.marked_stats().count(), 0);
        assert!(t.marked_entries().is_empty());
    }

    #[test]
    fn targets_exclude_marked_entries_that_do_not_show() {
        let mut t = tab_at(
            "/x",
            vec![file("a.txt", 1), file("b.txt", 2), file("c.md", 4)],
        );
        t.mark_all(true);
        type_filter(&mut t, "md");
        t.keep_filter();
        let targets: Vec<_> = t.target_entries().iter().map(|e| e.name()).collect();
        assert_eq!(targets, ["c.md"]);
        t.clear_filter();
        t.set_cursor(1);
        type_filter(&mut t, "a.t");
        t.keep_filter();
        t.mark_all(false);
        t.clear_filter();
        t.mark_all(false);
        t.set_cursor(1);
        t.toggle_mark_cursor();
        type_filter(&mut t, "c.m");
        t.keep_filter();
        assert_eq!(t.marked_entries().len(), 0);
        let targets: Vec<_> = t.target_entries().iter().map(|e| e.name()).collect();
        assert_eq!(targets, ["c.md"]);
    }

    #[test]
    fn filter_on_a_large_tab_uses_the_background_sort_view() {
        let mut t = Tab::new(Location::local("/"));
        let g = t.begin_load(false);
        t.apply_batch(g, many(SYNC_SORT_LIMIT + 10), false);
        t.run_sort_jobs(false);
        type_filter(&mut t, "f0000");
        assert!(t.row_count() > 10 && t.row_count() < SYNC_SORT_LIMIT);
        assert!(names(&t).contains(&"f00000".to_string()));
        t.clear_filter();
        assert_eq!(t.row_count(), SYNC_SORT_LIMIT + 10);
    }

    #[test]
    #[ignore = "timing; run with --release"]
    fn filter_100k_timing() {
        let mut t = Tab::new(Location::local("/"));
        let g = t.begin_load(false);
        t.apply_batch(g, many(100_000), false);
        t.run_sort_jobs(false);
        for text in ["f", "f0", "f01", "f012"] {
            let start = Instant::now();
            t.clear_filter();
            let mut elapsed = std::time::Duration::ZERO;
            for c in text.chars() {
                let s = Instant::now();
                t.push_filter(c);
                elapsed += s.elapsed();
            }
            eprintln!("{text}: total {elapsed:?}, rows {}", t.row_count());
            let _ = start;
        }
        let s = Instant::now();
        t.clear_filter();
        t.push_filter('9');
        eprintln!("single '9' from full: {:?}", s.elapsed());
    }
}
