//! The synchronization of two directory trees: the tree walk, the
//! filter and the sync plan.
//!
//! [`walk`] reads a tree through the VFS. [`plan`] is a pure function.
//! It compares two trees and gives a [`SyncAction`] for each path. It
//! does no file system operations. For the method Content, [`plan`]
//! marks the pairs of files with the state [`SyncState::Check`]. A job
//! compares their bytes. Then [`apply_content`] sets the final state.
//!
//! Rules of [`plan`]:
//!
//! - Equal entries get `None`.
//! - An entry on one side only gets a copy to the other side when the
//!   direction allows it. With the option Delete, an entry that is only
//!   in the target gets a delete.
//! - With one direction, a different entry gets the copy in that
//!   direction. The age has no effect.
//! - With the direction Both and the method Time, the newer entry gets
//!   a copy to the other side.
//! - With the direction Both and the method Size or Content, a
//!   different entry is a conflict.
//! - Two entries with the same path and different types are a conflict.
//!   A conflict gets `None`, also with one direction. The replacement
//!   of a file by a directory, or of a directory by a file, needs a
//!   choice of the user.
//! - A directory on one side only gets one row. The rows of its entries
//!   do not show. The same applies to a directory with a conflict or an
//!   error.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use globset::GlobSet;

use crate::compare::{Method, Verdict, judge_pair};
use crate::config::pattern_set;
use crate::entry::{Entry, EntryKind};
use crate::location::Location;
use crate::ops::{Control, OpError, SyncJob};
use crate::vfs::{DEFAULT_BATCH, Vfs, VfsError};

/// The filter of the files. Directories always agree with the filter.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    text: String,
    include: Option<GlobSet>,
    exclude: Option<GlobSet>,
}

impl PartialEq for Filter {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for Filter {}

impl Filter {
    /// Make a filter from patterns with `;` between them. A pattern
    /// with `!` at the start removes the files that agree with it. When
    /// no pattern is positive, all files agree. The case of the letters
    /// is not important.
    pub fn new(text: &str) -> Result<Filter, String> {
        let mut include = Vec::new();
        let mut exclude = Vec::new();
        for part in text.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            match part.strip_prefix('!') {
                Some(rest) => exclude.push(rest),
                None => include.push(part),
            }
        }
        let build = |v: &[&str]| -> Result<Option<GlobSet>, String> {
            if v.is_empty() {
                Ok(None)
            } else {
                pattern_set(&v.join(";")).map(Some)
            }
        };
        Ok(Filter {
            text: text.to_string(),
            include: build(&include)?,
            exclude: build(&exclude)?,
        })
    }

    /// True when a file with this name takes part.
    pub fn allows(&self, name: &OsStr) -> bool {
        let path = Path::new(name);
        if let Some(inc) = &self.include
            && !inc.is_match(path)
        {
            return false;
        }
        !self.exclude.as_ref().is_some_and(|e| e.is_match(path))
    }
}

/// The options of [`walk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkOptions {
    /// Go into subdirectories.
    pub subdirs: bool,
    /// Include the entries with a name that starts with `.`.
    pub hidden: bool,
    /// The filter of the files.
    pub filter: Filter,
}

impl Default for WalkOptions {
    fn default() -> Self {
        WalkOptions {
            subdirs: true,
            hidden: true,
            filter: Filter::default(),
        }
    }
}

/// The entries of a directory tree. The keys are paths relative to the
/// root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    /// Each relative path with its entry.
    pub entries: BTreeMap<PathBuf, Entry>,
    /// The relative paths of the directories that the walk could not read.
    pub errors: Vec<PathBuf>,
}

fn vfs_error(path: &Path, e: VfsError) -> OpError {
    OpError::Io {
        op: "read",
        path: path.to_path_buf(),
        source: std::io::Error::other(e.to_string()),
    }
}

/// Read the tree below `root`. The walk does not follow links.
///
/// An error in the root gives an `Err`. An error in a subdirectory
/// goes to [`Tree::errors`] and the walk continues. The stop signal of
/// `ctl` gives `Err(OpError::Stopped)`.
pub async fn walk(
    vfs: Arc<dyn Vfs>,
    root: &Path,
    opts: &WalkOptions,
    ctl: &Control,
) -> Result<Tree, OpError> {
    walk_counted(vfs, root, opts, ctl, &AtomicU64::new(0)).await
}

/// Read the tree like [`walk`]. The walk adds each entry that it keeps
/// to `count`. Another task can read the number for a progress display.
pub async fn walk_counted(
    vfs: Arc<dyn Vfs>,
    root: &Path,
    opts: &WalkOptions,
    ctl: &Control,
    count: &AtomicU64,
) -> Result<Tree, OpError> {
    let mut tree = Tree::default();
    let mut todo = vec![PathBuf::new()];
    while let Some(rel) = todo.pop() {
        let dir = root.join(&rel);
        let mut rx = vfs.read_dir(&dir, DEFAULT_BATCH);
        let mut failed = None;
        let mut found = Vec::new();
        while let Some(batch) = rx.recv().await {
            if ctl.is_stop_set() {
                return Err(OpError::Stopped);
            }
            match batch {
                Ok(b) => found.extend(b),
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        if ctl.is_stop_set() {
            return Err(OpError::Stopped);
        }
        if let Some(e) = failed {
            if rel.as_os_str().is_empty() {
                return Err(vfs_error(&dir, e));
            }
            tree.errors.push(rel);
            continue;
        }
        for entry in found {
            if !opts.hidden && entry.is_hidden() {
                continue;
            }
            let is_dir = entry.kind() == EntryKind::Dir;
            if !is_dir && !opts.filter.allows(entry.name()) {
                continue;
            }
            let path = rel.join(entry.name());
            if is_dir && opts.subdirs {
                todo.push(path.clone());
            }
            tree.entries.insert(path, entry);
            count.fetch_add(1, Ordering::Relaxed);
        }
    }
    tree.errors.sort();
    Ok(tree)
}

/// The direction of a synchronization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    LeftToRight,
    RightToLeft,
    Both,
}

/// The options of [`plan`].
#[derive(Debug, Clone, Copy)]
pub struct SyncOptions {
    pub method: Method,
    pub direction: Direction,
    /// Delete the entries that are only in the target. It has no
    /// effect with the direction Both.
    pub delete: bool,
}

/// The action for one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncAction {
    /// Copy the left entry to the right side. Replace the right entry.
    CopyRight,
    /// Copy the right entry to the left side. Replace the left entry.
    CopyLeft,
    /// Delete the right entry.
    DeleteRight,
    /// Delete the left entry.
    DeleteLeft,
    /// Do nothing.
    None,
    /// The walk or the compare could not read the entry.
    Error,
}

/// The state of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncState {
    Equal,
    LeftOnly,
    RightOnly,
    /// Both sides have the entry and the left entry is newer.
    LeftNewer,
    /// Both sides have the entry and the right entry is newer.
    RightNewer,
    /// The entries are different and no side is newer.
    Different,
    /// The types are different, or the entries are different and the
    /// direction Both has no newer side.
    Conflict,
    /// The content of the two files must be compared.
    Check,
    /// An error in the walk or the compare.
    Error,
}

/// One row of the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncRow {
    pub path: PathBuf,
    pub left: Option<Entry>,
    pub right: Option<Entry>,
    pub state: SyncState,
    pub action: SyncAction,
}

/// The rows of a synchronization in the order of the paths.
#[derive(Debug, Clone, Default)]
pub struct SyncPlan {
    pub rows: Vec<SyncRow>,
    /// The left tree and the right tree of the preview. A delete of a
    /// directory removes only the entries that the preview found.
    pub trees: Arc<[Tree; 2]>,
}

impl SyncPlan {
    /// Make the sync job for the rows with an action.
    ///
    /// For each delete of a directory, the job gets the entries below the
    /// directory from the tree of the preview. The job deletes only these
    /// entries. When `walk` has no subdirectories, the preview has no
    /// entries below a directory. Then the delete removes only empty
    /// directories.
    pub fn job(&self, left: Location, right: Location, verify: bool, walk: WalkOptions) -> SyncJob {
        let rows: Vec<SyncRow> = self
            .rows
            .iter()
            .filter(|r| !matches!(r.action, SyncAction::None | SyncAction::Error))
            .cloned()
            .collect();
        let mut contents = BTreeMap::new();
        for r in &rows {
            let (side, entry) = match r.action {
                SyncAction::DeleteLeft => (0, &r.left),
                SyncAction::DeleteRight => (1, &r.right),
                _ => continue,
            };
            if entry.as_ref().is_some_and(|e| e.kind() == EntryKind::Dir) {
                let below = self.trees[side]
                    .entries
                    .range::<PathBuf, _>(r.path.clone()..)
                    .take_while(|(p, _)| p.starts_with(&r.path))
                    .filter_map(|(p, e)| {
                        let rel = p.strip_prefix(&r.path).ok()?;
                        (!rel.as_os_str().is_empty()).then(|| (rel.to_path_buf(), e.clone()))
                    })
                    .collect();
                contents.insert(r.path.clone(), below);
            }
        }
        SyncJob {
            left,
            right,
            rows,
            verify,
            walk,
            contents,
        }
    }

    /// The indices of the rows with the state `Check`.
    pub fn check_rows(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.state == SyncState::Check)
            .map(|(i, _)| i)
            .collect()
    }
}

fn action_for(state: SyncState, opts: &SyncOptions) -> SyncAction {
    use Direction::{Both, LeftToRight as Ltr, RightToLeft as Rtl};
    use SyncAction as A;
    let delete = opts.delete;
    match (state, opts.direction) {
        (SyncState::LeftOnly, Ltr | Both) => A::CopyRight,
        (SyncState::LeftOnly, Rtl) if delete => A::DeleteLeft,
        (SyncState::RightOnly, Rtl | Both) => A::CopyLeft,
        (SyncState::RightOnly, Ltr) if delete => A::DeleteRight,
        (SyncState::LeftNewer, Ltr | Both) | (SyncState::RightNewer, Ltr) => A::CopyRight,
        (SyncState::RightNewer, Rtl | Both) | (SyncState::LeftNewer, Rtl) => A::CopyLeft,
        (SyncState::Different, Ltr) => A::CopyRight,
        (SyncState::Different, Rtl) => A::CopyLeft,
        (SyncState::Error, _) => A::Error,
        _ => A::None,
    }
}

fn state_of_pair(l: &Entry, r: &Entry, opts: &SyncOptions) -> SyncState {
    let both = opts.direction == Direction::Both;
    if (l.kind() == EntryKind::Dir) != (r.kind() == EntryKind::Dir) {
        return SyncState::Conflict;
    }
    match judge_pair(l, r, opts.method) {
        Verdict::Equal => SyncState::Equal,
        Verdict::Left => SyncState::LeftNewer,
        Verdict::Right => SyncState::RightNewer,
        Verdict::Check => SyncState::Check,
        Verdict::Both if l.kind() != r.kind() || both => SyncState::Conflict,
        Verdict::Both => SyncState::Different,
    }
}

/// Make the plan for two trees. This function does no file system
/// operations.
pub fn plan(left: &Tree, right: &Tree, opts: &SyncOptions) -> SyncPlan {
    plan_owned(left.clone(), right.clone(), opts)
}

/// Make the plan like [`plan`]. The plan keeps the two trees and does
/// not copy them.
pub fn plan_owned(left: Tree, right: Tree, opts: &SyncOptions) -> SyncPlan {
    let rows = plan_rows(&left, &right, opts);
    SyncPlan {
        rows,
        trees: Arc::new([left, right]),
    }
}

fn plan_rows(left: &Tree, right: &Tree, opts: &SyncOptions) -> Vec<SyncRow> {
    let errors: BTreeSet<&Path> = left
        .errors
        .iter()
        .chain(&right.errors)
        .map(PathBuf::as_path)
        .collect();
    let paths: BTreeSet<&PathBuf> = left.entries.keys().chain(right.entries.keys()).collect();
    let is_dir = |t: &Tree, p: &Path| t.entries.get(p).is_some_and(|e| e.kind() == EntryKind::Dir);
    let hidden_by_parent = |p: &Path| {
        p.ancestors()
            .skip(1)
            .filter(|a| !a.as_os_str().is_empty())
            .any(|a| !is_dir(left, a) || !is_dir(right, a) || errors.contains(a))
    };
    let mut rows = Vec::new();
    for path in paths {
        if hidden_by_parent(path) {
            continue;
        }
        let l = left.entries.get(path);
        let r = right.entries.get(path);
        let state = if errors.contains(path.as_path()) {
            SyncState::Error
        } else {
            match (l, r) {
                (Some(l), Some(r)) => state_of_pair(l, r, opts),
                (Some(_), None) => SyncState::LeftOnly,
                _ => SyncState::RightOnly,
            }
        };
        rows.push(SyncRow {
            path: path.clone(),
            left: l.cloned(),
            right: r.cloned(),
            state,
            action: action_for(state, opts),
        });
    }
    rows
}

/// True when the delete of `delete` removes the target of the copy of
/// `copy`. The delete is on the side that the copy writes, and the path
/// of the delete contains the path of the copy.
pub fn delete_undoes_copy(delete: &SyncRow, copy: &SyncRow) -> bool {
    let same_side = matches!(
        (delete.action, copy.action),
        (SyncAction::DeleteRight, SyncAction::CopyRight)
            | (SyncAction::DeleteLeft, SyncAction::CopyLeft)
    );
    same_side && copy.path != delete.path && copy.path.starts_with(&delete.path)
}

/// True when one root of a sync contains the other root.
///
/// A sync of such roots can copy into its source or delete its source.
/// The function compares the paths of the local files that hold the
/// roots, see [`Location::local_anchor`]. Two remote VFS with the same
/// server are one file system. The function removes `.` and `..` from
/// the paths, then it compares their components. It does no file system
/// operations, thus it does not resolve links. The sync job also
/// compares the resolved paths of local roots.
pub fn roots_overlap(a: &Location, b: &Location) -> bool {
    let (a, b) = (a.local_anchor(), b.local_anchor());
    let same_fs = a.vfs.id() == b.vfs.id()
        || matches!((a.vfs.server(), b.vfs.server()), (Some(x), Some(y)) if x == y);
    let (a, b) = (normalize(&a.path), normalize(&b.path));
    same_fs && (a.starts_with(&b) || b.starts_with(&a))
}

/// Remove `.` and `..` from a path without a file system operation. A
/// `..` at the root stays at the root.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// Apply the result of a content compare to the rows with the state
/// `Check`.
///
/// `checked` has the row indices that the job compared, for example
/// from [`SyncPlan::check_rows`]. `differ` and `errored` have indices
/// in `checked`. A checked row in `errored` gets the state and the
/// action Error. A row in `differ` gets the state Different, or Conflict
/// with the direction Both. Other checked rows are equal. A row that is
/// not in `checked`, for example after a stop, keeps the state `Check`.
pub fn apply_content(
    plan: &mut SyncPlan,
    opts: &SyncOptions,
    checked: &[usize],
    differ: &[usize],
    errored: &[usize],
) {
    for (i, &row) in checked.iter().enumerate() {
        let Some(r) = plan.rows.get_mut(row) else {
            continue;
        };
        if r.state != SyncState::Check {
            continue;
        }
        r.state = if errored.contains(&i) {
            SyncState::Error
        } else if differ.contains(&i) {
            if opts.direction == Direction::Both {
                SyncState::Conflict
            } else {
                SyncState::Different
            }
        } else {
            SyncState::Equal
        };
        r.action = action_for(r.state, opts);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::vfs::LocalVfs;
    use SyncAction as A;
    use SyncState as S;

    fn ent(name: &str, kind: EntryKind, size: u64, mtime: i64) -> Entry {
        Entry::new(
            Box::<OsStr>::from(OsStr::new(name)),
            kind,
            size,
            mtime,
            0,
            0o644,
        )
    }

    fn tree(items: &[(&str, EntryKind, u64, i64)]) -> Tree {
        let mut t = Tree::default();
        for (p, k, s, m) in items {
            let name = Path::new(p).file_name().unwrap().to_str().unwrap();
            t.entries.insert(PathBuf::from(p), ent(name, *k, *s, *m));
        }
        t
    }

    const F: EntryKind = EntryKind::File;
    const D: EntryKind = EntryKind::Dir;

    fn opts(method: Method, direction: Direction, delete: bool) -> SyncOptions {
        SyncOptions {
            method,
            direction,
            delete,
        }
    }

    fn one(
        l: Option<(EntryKind, u64, i64)>,
        r: Option<(EntryKind, u64, i64)>,
        o: SyncOptions,
    ) -> (S, A) {
        let mk = |x: Option<(EntryKind, u64, i64)>| {
            x.map(|(k, s, m)| tree(&[("f", k, s, m)]))
                .unwrap_or_default()
        };
        let p = plan(&mk(l), &mk(r), &o);
        assert_eq!(p.rows.len(), 1);
        (p.rows[0].state, p.rows[0].action)
    }

    #[test]
    fn plan_table() {
        use Direction::*;
        use Method::*;
        let f = |s, m| Some((F, s, m));
        let cases = [
            // equal
            (
                f(1, 100),
                f(1, 101),
                opts(Time, Both, false),
                (S::Equal, A::None),
            ),
            (
                f(1, 100),
                f(1, 100),
                opts(Size, Both, true),
                (S::Equal, A::None),
            ),
            // one side only
            (
                f(1, 1),
                None,
                opts(Time, Both, false),
                (S::LeftOnly, A::CopyRight),
            ),
            (
                None,
                f(1, 1),
                opts(Time, Both, false),
                (S::RightOnly, A::CopyLeft),
            ),
            (
                f(1, 1),
                None,
                opts(Time, LeftToRight, false),
                (S::LeftOnly, A::CopyRight),
            ),
            (
                None,
                f(1, 1),
                opts(Time, LeftToRight, false),
                (S::RightOnly, A::None),
            ),
            (
                None,
                f(1, 1),
                opts(Time, LeftToRight, true),
                (S::RightOnly, A::DeleteRight),
            ),
            (
                f(1, 1),
                None,
                opts(Time, RightToLeft, true),
                (S::LeftOnly, A::DeleteLeft),
            ),
            (
                f(1, 1),
                None,
                opts(Time, RightToLeft, false),
                (S::LeftOnly, A::None),
            ),
            (
                None,
                f(1, 1),
                opts(Time, Both, true),
                (S::RightOnly, A::CopyLeft),
            ),
            // one direction: age has no effect
            (
                f(1, 100),
                f(2, 500),
                opts(Time, LeftToRight, false),
                (S::RightNewer, A::CopyRight),
            ),
            (
                f(1, 500),
                f(2, 100),
                opts(Time, RightToLeft, false),
                (S::LeftNewer, A::CopyLeft),
            ),
            (
                f(1, 1),
                f(2, 1),
                opts(Size, LeftToRight, false),
                (S::Different, A::CopyRight),
            ),
            (
                f(1, 1),
                f(2, 1),
                opts(Size, RightToLeft, false),
                (S::Different, A::CopyLeft),
            ),
            // both: time
            (
                f(1, 500),
                f(1, 100),
                opts(Time, Both, false),
                (S::LeftNewer, A::CopyRight),
            ),
            (
                f(1, 100),
                f(1, 500),
                opts(Time, Both, false),
                (S::RightNewer, A::CopyLeft),
            ),
            // both: size and content
            (
                f(1, 1),
                f(2, 1),
                opts(Size, Both, false),
                (S::Conflict, A::None),
            ),
            (
                f(1, 1),
                f(2, 1),
                opts(Content, Both, false),
                (S::Conflict, A::None),
            ),
            (
                f(3, 1),
                f(3, 1),
                opts(Content, Both, false),
                (S::Check, A::None),
            ),
            (
                f(3, 1),
                f(3, 1),
                opts(Content, LeftToRight, false),
                (S::Check, A::None),
            ),
            // type conflict
            (
                f(1, 1),
                Some((D, 0, 1)),
                opts(Time, Both, false),
                (S::Conflict, A::None),
            ),
            (
                f(1, 1),
                Some((D, 0, 1)),
                opts(Time, LeftToRight, true),
                (S::Conflict, A::None),
            ),
            // directories
            (
                Some((D, 0, 1)),
                Some((D, 0, 900)),
                opts(Time, Both, false),
                (S::Equal, A::None),
            ),
            (
                Some((D, 0, 1)),
                None,
                opts(Time, Both, false),
                (S::LeftOnly, A::CopyRight),
            ),
        ];
        for (i, (l, r, o, want)) in cases.into_iter().enumerate() {
            assert_eq!(one(l, r, o), want, "case {i}");
        }
    }

    #[test]
    fn rows_are_sorted_and_children_of_one_sided_dirs_hidden() {
        let l = tree(&[
            ("b", F, 1, 1),
            ("d", D, 0, 1),
            ("d/x", F, 1, 1),
            ("a", F, 1, 1),
        ]);
        let r = tree(&[("a", F, 1, 1), ("e", D, 0, 1), ("e/y", F, 1, 1)]);
        let p = plan(&l, &r, &opts(Method::Time, Direction::Both, false));
        let paths: Vec<_> = p.rows.iter().map(|r| r.path.to_str().unwrap()).collect();
        assert_eq!(paths, ["a", "b", "d", "e"]);
        assert_eq!(p.rows[2].action, A::CopyRight);
        assert_eq!(p.rows[3].action, A::CopyLeft);
    }

    #[test]
    fn delete_of_dir_has_one_row() {
        let l = tree(&[]);
        let r = tree(&[
            ("d", D, 0, 1),
            ("d/x", F, 1, 1),
            ("d/s", D, 0, 1),
            ("d/s/z", F, 1, 1),
        ]);
        let p = plan(&l, &r, &opts(Method::Time, Direction::LeftToRight, true));
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].action, A::DeleteRight);
    }

    // Issue 17: the job gets the entries of the preview below a deleted
    // directory. Without subdirectories, the preview has none.
    #[test]
    fn job_has_the_preview_entries_of_a_deleted_directory() {
        let l = tree(&[]);
        let r = tree(&[
            ("d", D, 0, 1),
            ("d/x", F, 1, 1),
            ("d/s", D, 0, 1),
            ("d/s/z", F, 1, 1),
            ("d2", D, 0, 1),
            ("e", F, 1, 1),
        ]);
        let p = plan(&l, &r, &opts(Method::Time, Direction::LeftToRight, true));
        let job = p.job(
            Location::local("/l"),
            Location::local("/r"),
            false,
            WalkOptions::default(),
        );
        assert_eq!(job.rows.len(), 3);
        let below: Vec<_> = job.contents[Path::new("d")].keys().cloned().collect();
        let want: Vec<PathBuf> = ["s", "s/z", "x"].iter().map(PathBuf::from).collect();
        assert_eq!(below, want);
        assert!(job.contents[Path::new("d2")].is_empty());
        assert!(!job.contents.contains_key(Path::new("e")));
        let flat = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        // Issue 31: without subdirectories, the job also gets only the
        // entries of the preview. It does not read new entries.
        let job = p.job(Location::local("/l"), Location::local("/r"), false, flat);
        assert!(job.contents[Path::new("d2")].is_empty());
        assert_eq!(job.contents[Path::new("d")].len(), 3);
    }

    #[test]
    fn children_of_a_type_conflict_are_hidden() {
        let l = tree(&[("d", F, 1, 1)]);
        let r = tree(&[("d", D, 0, 1), ("d/x", F, 1, 1)]);
        let p = plan(&l, &r, &opts(Method::Time, Direction::Both, true));
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].state, S::Conflict);
    }

    #[test]
    fn error_dir_hides_children_and_never_deletes() {
        let mut l = tree(&[("d", D, 0, 1)]);
        l.errors.push(PathBuf::from("d"));
        let r = tree(&[("d", D, 0, 1), ("d/x", F, 1, 1)]);
        let p = plan(&l, &r, &opts(Method::Time, Direction::LeftToRight, true));
        assert_eq!(p.rows.len(), 1);
        assert_eq!((p.rows[0].state, p.rows[0].action), (S::Error, A::Error));
    }

    #[test]
    fn apply_content_sets_state() {
        let l = tree(&[
            ("a", F, 3, 1),
            ("b", F, 3, 1),
            ("c", F, 3, 1),
            ("d", F, 3, 1),
        ]);
        let r = l.clone();
        let o = opts(Method::Content, Direction::LeftToRight, false);
        let mut p = plan(&l, &r, &o);
        let checked = p.check_rows();
        assert_eq!(checked, [0, 1, 2, 3]);
        apply_content(&mut p, &o, &checked[..3], &[1], &[2]);
        let got: Vec<_> = p.rows.iter().map(|r| (r.state, r.action)).collect();
        assert_eq!(
            got,
            [
                (S::Equal, A::None),
                (S::Different, A::CopyRight),
                (S::Error, A::Error),
                (S::Check, A::None),
            ]
        );
        let ob = opts(Method::Content, Direction::Both, false);
        let mut p = plan(&l, &r, &ob);
        apply_content(&mut p, &ob, &[0], &[0], &[]);
        assert_eq!((p.rows[0].state, p.rows[0].action), (S::Conflict, A::None));
    }

    // Issue 16: nested roots overlap in both directions.
    #[test]
    fn nested_roots_overlap() {
        let loc = |p: &str| Location::local(p);
        assert!(roots_overlap(&loc("/t/source"), &loc("/t")));
        assert!(roots_overlap(&loc("/t"), &loc("/t/source")));
        assert!(roots_overlap(&loc("/t"), &loc("/t")));
        assert!(!roots_overlap(&loc("/t/a"), &loc("/t/b")));
        assert!(!roots_overlap(&loc("/t/source"), &loc("/t/sourced")));
    }

    /// A remote VFS with only an identity and a server.
    #[derive(Debug)]
    struct Remote(&'static str, &'static str);

    #[async_trait::async_trait]
    impl Vfs for Remote {
        fn id(&self) -> &str {
            self.0
        }
        fn server(&self) -> Option<String> {
            Some(self.1.to_string())
        }
        fn read_dir(
            &self,
            _: &Path,
            _: usize,
        ) -> tokio::sync::mpsc::Receiver<crate::vfs::VfsResult<Vec<Entry>>> {
            tokio::sync::mpsc::channel(1).1
        }
        async fn metadata(&self, p: &Path) -> crate::vfs::VfsResult<Entry> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> crate::vfs::VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
    }

    // Issue 32: remote roots with `.` and `..`, and two connections to
    // one server.
    #[test]
    fn remote_roots_overlap_after_normalization() {
        let a: Arc<dyn Vfs> = Arc::new(Remote("sftp:a", "h:22"));
        let b: Arc<dyn Vfs> = Arc::new(Remote("sftp:b", "h:22"));
        let other: Arc<dyn Vfs> = Arc::new(Remote("sftp:c", "h2:22"));
        let loc = |v: &Arc<dyn Vfs>, p: &str| Location::new(Arc::clone(v), p);
        assert!(roots_overlap(&loc(&a, "/t/a/.."), &loc(&a, "/t")));
        assert!(roots_overlap(&loc(&a, "/t"), &loc(&a, "/t/./a/../b")));
        assert!(roots_overlap(&loc(&a, "/x/../t/a"), &loc(&a, "/t")));
        assert!(roots_overlap(&loc(&a, "/../t"), &loc(&a, "/t/a")));
        // Two connections to one server.
        assert!(roots_overlap(&loc(&a, "/t/a"), &loc(&b, "/t")));
        // Separate siblings and another server stay valid.
        assert!(!roots_overlap(&loc(&a, "/t/a"), &loc(&a, "/t/b")));
        assert!(!roots_overlap(&loc(&a, "/t/a/../b"), &loc(&a, "/t/a")));
        assert!(!roots_overlap(&loc(&a, "/t/a"), &loc(&b, "/t/b")));
        assert!(!roots_overlap(&loc(&a, "/t/a"), &loc(&other, "/t")));
    }

    #[test]
    fn filter_rules() {
        let f = Filter::new("*.TXT;*.rs;!skip*").unwrap();
        assert!(f.allows(OsStr::new("a.txt")));
        assert!(f.allows(OsStr::new("b.rs")));
        assert!(!f.allows(OsStr::new("c.png")));
        assert!(!f.allows(OsStr::new("skip.txt")));
        let only_neg = Filter::new("!*.o").unwrap();
        assert!(only_neg.allows(OsStr::new("a.c")));
        assert!(!only_neg.allows(OsStr::new("a.o")));
        assert!(Filter::new("*").unwrap().allows(OsStr::new("x")));
        assert!(Filter::default().allows(OsStr::new("x")));
        assert!(Filter::new("[").is_err());
    }

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    #[tokio::test]
    async fn walk_reads_tree_and_applies_options() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("a.txt"));
        touch(&r.join("b.png"));
        touch(&r.join(".h.txt"));
        touch(&r.join("sub/c.txt"));
        touch(&r.join("sub/d.png"));
        let vfs: Arc<dyn Vfs> = Arc::new(LocalVfs);
        let ctl = Control::new();
        let keys = |t: &Tree| -> Vec<String> {
            t.entries
                .keys()
                .map(|p| p.to_str().unwrap().to_string())
                .collect()
        };
        let all = walk(vfs.clone(), r, &WalkOptions::default(), &ctl)
            .await
            .unwrap();
        assert_eq!(
            keys(&all),
            [".h.txt", "a.txt", "b.png", "sub", "sub/c.txt", "sub/d.png"]
        );
        let o = WalkOptions {
            subdirs: true,
            hidden: false,
            filter: Filter::new("*.txt").unwrap(),
        };
        let some = walk(vfs.clone(), r, &o, &ctl).await.unwrap();
        assert_eq!(keys(&some), ["a.txt", "sub", "sub/c.txt"]);
        let o = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let flat = walk(vfs, r, &o, &ctl).await.unwrap();
        assert_eq!(keys(&flat), [".h.txt", "a.txt", "b.png", "sub"]);
    }

    #[tokio::test]
    async fn walk_counted_counts_the_kept_entries() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("a"));
        touch(&t.path().join("sub/b"));
        let vfs: Arc<dyn Vfs> = Arc::new(LocalVfs);
        let count = AtomicU64::new(0);
        let tree = walk_counted(
            vfs,
            t.path(),
            &WalkOptions::default(),
            &Control::new(),
            &count,
        )
        .await
        .unwrap();
        assert_eq!(count.load(Ordering::Relaxed), tree.entries.len() as u64);
        assert_eq!(tree.entries.len(), 3);
    }

    #[tokio::test]
    async fn walk_does_not_follow_links() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("real/f"));
        std::os::unix::fs::symlink(r.join("real"), r.join("link")).unwrap();
        std::os::unix::fs::symlink(r, r.join("real/loop")).unwrap();
        let vfs: Arc<dyn Vfs> = Arc::new(LocalVfs);
        let tree = walk(vfs, r, &WalkOptions::default(), &Control::new())
            .await
            .unwrap();
        let keys: Vec<_> = tree.entries.keys().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(keys, ["link", "real", "real/f", "real/loop"]);
        assert_eq!(tree.entries[Path::new("link")].kind(), EntryKind::Symlink);
    }

    #[tokio::test]
    async fn walk_records_errors_in_subdirs() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("ok/f"));
        touch(&r.join("locked/f"));
        std::fs::set_permissions(r.join("locked"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let vfs: Arc<dyn Vfs> = Arc::new(LocalVfs);
        let res = walk(vfs.clone(), r, &WalkOptions::default(), &Control::new()).await;
        std::fs::set_permissions(r.join("locked"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let tree = res.unwrap();
        if rustix::process::geteuid().is_root() {
            return;
        }
        assert_eq!(tree.errors, [PathBuf::from("locked")]);
        assert!(tree.entries.contains_key(Path::new("ok/f")));
        assert!(tree.entries.contains_key(Path::new("locked")));
        assert!(!tree.entries.contains_key(Path::new("locked/f")));
    }

    #[tokio::test]
    async fn walk_error_in_root_and_stop() {
        let t = tempfile::tempdir().unwrap();
        let vfs: Arc<dyn Vfs> = Arc::new(LocalVfs);
        let missing = t.path().join("missing");
        let e = walk(
            vfs.clone(),
            &missing,
            &WalkOptions::default(),
            &Control::new(),
        )
        .await;
        assert!(matches!(e, Err(OpError::Io { .. })));
        touch(&t.path().join("a/f"));
        let ctl = Control::new();
        ctl.stop();
        let e = walk(vfs, t.path(), &WalkOptions::default(), &ctl).await;
        assert!(matches!(e, Err(OpError::Stopped)));
    }
}
