//! The sync job: it copies and deletes the entries of a sync plan.
//!
//! The job does all copies first. It does the deletes only after all
//! copies are complete. The job uses the copy engines of the other
//! jobs: [`run_transfer`], [`run_download`] and [`run_upload`]. Thus
//! each copy writes a temporary file, calls `fsync` and renames the
//! file. A replacement of a target uses the same steps. The job deletes
//! each file or link alone, just after its check. The delete is not
//! recursive.
//!
//! These rules keep the data safe:
//!
//! - Before a replacement and before a delete, the job reads the
//!   metadata of the target again. When the size or the time changed
//!   after the tree walk, it asks the user.
//! - When a copy failed or the user skipped it, the job asks the user
//!   before the deletes: "Delete anyway" or "Stop".
//! - A delete of a directory removes only the entries that the preview
//!   found with the filter. Then it removes the directories that are
//!   empty. Thus an entry that the filter or the hidden option excluded
//!   stays. An entry that is not in the preview also stays. Without
//!   subdirectories, the preview has no entries below a directory. Thus
//!   the delete removes only empty directories.
//! - A delete does not follow links.
//! - A delete of a directory includes the deletes of the entries below
//!   it on the same side. Thus a changed entry gets one question.
//! - The job never writes to an archive and never deletes in an archive.
//! - The job refuses two roots where one root contains the other. For
//!   local roots, it also compares the device and inode of the
//!   directories and the paths from the mount table. Thus a bind mount
//!   does not hide an overlap.
//! - The job refuses a root in a result tab or in the stash. It refuses
//!   a local or remote root that is gone or that is not a directory.
//! - The job refuses a delete of a directory with a copy into it.
//!
//! Limits: the copy of a directory that exists only in the source
//! copies all of its content, also the entries that the filter
//! excludes. The option Verify for a remote copy or a copy from an
//! archive checks the files after the engine finished a group without
//! a skip. The times of the entries have a precision of one second.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::io::AsyncReadExt;
use tokio::runtime::Handle;

use super::extract::vfs_error;
use super::remove::remove_rel;
use super::run::{
    ConflictChoice, ErrorChoice, Handler, Mode, Options, Progress, Report, run_transfer,
};
use super::upload::{run_download, run_upload};
use super::{Control, OpError};
use crate::entry::{Entry, EntryKind};
use crate::location::Location;
use crate::sync::{SyncAction, SyncRow, WalkOptions, delete_undoes_copy, roots_overlap, walk};
use crate::vfs::{DEFAULT_BATCH, VfsError};

/// The size of the read buffer of the check of the content.
const BUFFER: usize = 256 * 1024;

/// The data of a sync job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncJob {
    /// The root of the left tree.
    pub left: Location,
    /// The root of the right tree.
    pub right: Location,
    /// The rows of the plan. The job ignores the rows with the sync
    /// action `None` or `Error`.
    pub rows: Vec<SyncRow>,
    /// Compare the BLAKE3 hash of the source and of the target of each
    /// copy.
    pub verify: bool,
    /// The options of the tree walk. A delete of a directory uses them to
    /// find the entries that it can delete.
    pub walk: WalkOptions,
    /// For each delete of a directory, the entries below the directory
    /// in the preview. The keys of the inner map are relative to the
    /// directory. The delete keeps the entries that are not in the map.
    /// A directory without a value has no entries in the preview. Its
    /// delete removes only empty directories.
    pub contents: BTreeMap<PathBuf, BTreeMap<PathBuf, Entry>>,
}

/// The marker of a stopped job.
struct Stop;

type Flow<T = ()> = Result<T, Stop>;

/// True when the two entries have the same type, size and time.
fn same(a: &Entry, b: &Entry) -> bool {
    a.kind() == b.kind() && a.size() == b.size() && a.mtime() == b.mtime()
}

/// The state of the directories of a tree delete. The paths are relative
/// to the top of the tree.
struct TreeState {
    /// The last state of each directory that the user approved.
    approved: BTreeMap<PathBuf, Entry>,
    /// The directories that another program changed after their last
    /// approved state. The job does not read their state again.
    changed: BTreeSet<PathBuf>,
}

/// The location of `rel` below `root`. An empty `rel` gives `root`.
fn at(root: &Location, rel: &Path) -> Location {
    if rel.as_os_str().is_empty() {
        root.clone()
    } else {
        root.join(rel)
    }
}

/// Decode the octal escapes of a field of the mount table, for example
/// `\040` for a space. The other bytes stay as they are.
fn unescape(b: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        // An escape has exactly three octal digits.
        let code = b
            .get(i + 1..i + 4)
            .filter(|d| d.iter().all(|c| (b'0'..=b'7').contains(c)))
            .and_then(|d| {
                let v = d.iter().fold(0u16, |v, c| v * 8 + u16::from(c - b'0'));
                u8::try_from(v).ok()
            });
        match code {
            Some(c) if b[i] == b'\\' => {
                out.push(c);
                i += 4;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

/// The device and the path in its file system of the resolved local
/// path `path`. `table` is the content of `/proc/self/mountinfo`. The
/// function keeps the bytes of the paths, thus a name that is not UTF-8
/// has no effect on the other mounts.
///
/// A bind mount shows a directory at a second path. The mount table
/// gives the directory of the file system that each mount shows. Thus
/// two aliases of one directory get the same key.
///
/// A later mount at the same point or at a parent of the point hides an
/// earlier mount, but the table still lists it. The sequence of the
/// lines is not the sequence of the mounts, for example after a move.
/// Thus the function uses `mnt`, the ID of the mount that contains the
/// path, from [`mount_id`]. An ID that the table does not list gives
/// `None`, because the table is old. Without an ID, the function starts at the
/// root mount and goes from each mount to the child mount that contains
/// the path. When two children contain the path, one hides the other,
/// but the table does not tell which. Then the function gives `None`.
/// `None` also means that no mount contains the path.
fn fs_key(table: &[u8], path: &Path, mnt: Option<u64>) -> Option<(String, PathBuf)> {
    struct Mount<'a> {
        id: &'a [u8],
        parent: &'a [u8],
        dev: &'a [u8],
        root: PathBuf,
        point: PathBuf,
    }
    let all: Vec<Mount> = table
        .split(|&c| c == b'\n')
        .filter_map(|line| {
            let mut f = line.split(|&c| c == b' ');
            Some(Mount {
                id: f.next()?,
                parent: f.next()?,
                dev: f.next()?,
                root: unescape(f.next()?),
                point: unescape(f.next()?),
            })
        })
        .collect();
    let mounts: Vec<&Mount> = all.iter().filter(|m| path.starts_with(&m.point)).collect();
    let by_id = mnt.and_then(|id| {
        let id = id.to_string();
        mounts.iter().copied().find(|m| m.id == id.as_bytes())
    });
    let best = match (mnt, by_id) {
        (_, Some(m)) => m,
        // The kernel gives a mount that the table does not list. Thus
        // the table is old.
        (Some(_), None) => return None,
        (None, None) => {
            // A root mount has a parent that the table does not list.
            // The visible mount is known only when each step has one
            // candidate.
            let mut best = only(
                mounts
                    .iter()
                    .copied()
                    .filter(|m| m.parent == m.id || !all.iter().any(|p| p.id == m.parent)),
            )?;
            // The limit stops a loop in a damaged table.
            for _ in 0..mounts.len() {
                let id = best.id;
                let mut kids = mounts
                    .iter()
                    .copied()
                    .filter(|m| m.parent == id && m.id != id)
                    .peekable();
                if kids.peek().is_none() {
                    break;
                }
                best = only(kids)?;
            }
            best
        }
    };
    let rest = path.strip_prefix(&best.point).ok()?;
    let p = if rest.as_os_str().is_empty() {
        best.root.clone()
    } else {
        best.root.join(rest)
    };
    Some((String::from_utf8_lossy(best.dev).into_owned(), p))
}

/// The only item of `it`. `None` when `it` has no item or more than one.
fn only<T>(mut it: impl Iterator<Item = T>) -> Option<T> {
    let first = it.next()?;
    it.next().is_none().then_some(first)
}

/// The ID of the mount that contains `path`, from `statx`. The ID is the
/// first field of the mount table. `None` means that the kernel does
/// not give the ID.
///
/// Use `STATX_MNT_ID`, not `STATX_MNT_ID_UNIQUE`. Only the old ID is the
/// ID in the mount table.
fn mount_id(path: &Path) -> Option<u64> {
    // A test of a kernel without `STATX_MNT_ID`.
    #[cfg(test)]
    if std::env::var_os(tests::NO_MNT_ID_ENV).is_some() {
        return None;
    }
    use rustix::fs::{AtFlags, CWD, StatxFlags, statx};
    let st = statx(CWD, path, AtFlags::empty(), StatxFlags::MNT_ID).ok()?;
    (st.stx_mask & StatxFlags::MNT_ID.bits() != 0).then_some(st.stx_mnt_id)
}

/// The device and the inode of `path` and of each of its parents. The
/// list stops at the first path that the function cannot read.
fn identities(path: &Path) -> Vec<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    path.ancestors()
        .map_while(|p| std::fs::metadata(p).ok())
        .map(|m| (m.dev(), m.ino()))
        .collect()
}

#[cfg(test)]
thread_local! {
    /// A test runs this function after the read of the mount table.
    static AFTER_TABLE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// True when one of two resolved local paths contains the other through
/// a bind mount. A bind mount shows one directory at two paths, thus a
/// compare of the paths cannot find it. `None` means that the check is
/// not possible, for example without the mount table.
fn same_tree(a: &Path, b: &Path) -> Option<bool> {
    let before = [mount_id(a), mount_id(b)];
    let table = std::fs::read("/proc/self/mountinfo")
        .inspect_err(|e| tracing::warn!("sync: cannot read the mount table: {e}"))
        .ok();
    #[cfg(test)]
    if let Some(f) = AFTER_TABLE.with(|h| h.borrow_mut().take()) {
        f();
    }
    // A mount change after the read of the table makes the table old.
    // The second read of the IDs and of the table finds the change.
    let ids = [mount_id(a), mount_id(b)];
    // Without the IDs, only a second read of the table finds the change.
    let again = std::fs::read("/proc/self/mountinfo").ok();
    if ids != before || again != table {
        tracing::warn!("sync: the mounts changed during the overlap check");
        return None;
    }
    same_tree_in(table.as_deref(), a, b, ids)
}

/// The check of [`same_tree`] with the mount table `table`.
///
/// The function compares the identities (device and inode) of each
/// path with the identities of the parents of the other path. It also
/// compares the paths in the file systems from the mount table, because
/// the parents of an alias are not the parents of its directory.
/// `ids` are the mount IDs of `a` and `b` from [`mount_id`].
fn same_tree_in(table: Option<&[u8]>, a: &Path, b: &Path, ids: [Option<u64>; 2]) -> Option<bool> {
    let (ia, ib) = (identities(a), identities(b));
    let by_id =
        ia.first().is_some_and(|i| ib.contains(i)) || ib.first().is_some_and(|i| ia.contains(i));
    if by_id {
        return Some(true);
    }
    match (fs_key(table?, a, ids[0]), fs_key(table?, b, ids[1])) {
        (Some((da, pa)), Some((db, pb))) => {
            Some(da == db && (pa.starts_with(&pb) || pb.starts_with(&pa)))
        }
        _ => None,
    }
}

/// The handler for the engines. It gives the progress of all engine
/// calls as one progress, and it answers the conflicts of the planned
/// copies.
struct Inner<'a> {
    h: &'a mut dyn Handler,
    rt: &'a Handle,
    /// The progress of the engine calls that are complete.
    base: Progress,
    /// The last progress of the engine call that runs.
    last: Progress,
    /// The root of the target of the engine call.
    target: Location,
    /// The entries of the target at the time of the tree walk, for the
    /// targets that the engine call replaces.
    expected: HashMap<PathBuf, Entry>,
    skip_changed: bool,
    skip_errors: bool,
}

impl Inner<'_> {
    /// Add the progress of the engine call to the base.
    fn end_group(&mut self) {
        self.base.bytes_done += self.last.bytes_done;
        self.base.bytes_total += self.last.bytes_total;
        self.base.files_done += self.last.files_done;
        self.base.files_total += self.last.files_total;
        self.last = Progress::default();
    }

    /// Show `path` as the current item.
    fn note(&mut self, path: &Path) {
        let mut p = self.base.clone();
        p.current = path.to_path_buf();
        self.h.progress(&p);
    }

    /// Ask the user about a target that changed. The runners cannot take
    /// the choices "all", thus the answer is only for this target.
    fn ask_changed(
        &mut self,
        ask: impl FnOnce(&mut dyn Handler) -> ConflictChoice,
    ) -> ConflictChoice {
        if self.skip_changed {
            return ConflictChoice::Skip;
        }
        match ask(&mut *self.h) {
            ConflictChoice::OverwriteAll => ConflictChoice::Overwrite,
            ConflictChoice::SkipAll => {
                self.skip_changed = true;
                ConflictChoice::Skip
            }
            c => c,
        }
    }

    /// Decide for a target that exists. The job replaces a target of the
    /// plan that did not change. It asks the user for the other targets.
    fn decide(
        &mut self,
        dst: &Path,
        now: Option<Entry>,
        ask: impl FnOnce(&mut dyn Handler) -> ConflictChoice,
    ) -> ConflictChoice {
        let now = now.or_else(|| self.rt.block_on(self.target.vfs.metadata(dst)).ok());
        if let (Some(expected), Some(now)) = (self.expected.get(dst), &now)
            && same(expected, now)
        {
            return ConflictChoice::Overwrite;
        }
        self.ask_changed(ask)
    }
}

impl Handler for Inner<'_> {
    fn progress(&mut self, progress: &Progress) {
        self.last = progress.clone();
        let out = Progress {
            bytes_done: self.base.bytes_done + progress.bytes_done,
            bytes_total: self.base.bytes_total + progress.bytes_total,
            files_done: self.base.files_done + progress.files_done,
            files_total: self.base.files_total + progress.files_total,
            current: progress.current.clone(),
        };
        self.h.progress(&out);
    }

    fn error(&mut self, error: &OpError) -> ErrorChoice {
        if self.skip_errors {
            return ErrorChoice::Skip;
        }
        let choice = self.h.error(error);
        if choice == ErrorChoice::SkipAll {
            self.skip_errors = true;
        }
        choice
    }

    fn conflict(&mut self, src: &Path, dst: &Path) -> ConflictChoice {
        self.decide(dst, None, |h| h.conflict(src, dst))
    }

    fn conflict_entries(
        &mut self,
        src: &Path,
        src_entry: &Entry,
        dst: &Path,
        dst_entry: &Entry,
    ) -> ConflictChoice {
        self.decide(dst, Some(dst_entry.clone()), |h| {
            h.conflict_entries(src, src_entry, dst, dst_entry)
        })
    }

    fn confirm_delete(&mut self, problems: usize) -> bool {
        self.h.confirm_delete(problems)
    }

    fn delete_changed(&mut self, path: &Path, walked: &Entry, now: &Entry) -> ConflictChoice {
        self.h.delete_changed(path, walked, now)
    }
}

/// The answer of the check of a target before a delete.
enum Check {
    /// Delete the entry.
    Go,
    /// Do nothing with the entry.
    Leave,
}

/// The state of a directory before a delete without preview entries.
enum DirState {
    /// The directory has no entry.
    Empty,
    /// The directory has an entry.
    Full,
    /// The directory is gone.
    Gone,
}

struct Runner<'a> {
    rt: &'a Handle,
    ctl: &'a Control,
    job: &'a SyncJob,
    w: Inner<'a>,
    report: Report,
    /// The number of copies that failed or that the user skipped.
    problems: usize,
    /// The number of questions. A tree delete checks a parent again
    /// after a question, because a question can take a long time.
    questions: usize,
}

/// Do the copies and the deletes of a sync plan.
///
/// The function blocks. Call it in a blocking task of the runtime `rt`.
/// The report has the number of entries that are complete, the number
/// of entries that the job skipped and the flag `stopped`.
pub fn run_sync(rt: &Handle, job: &SyncJob, ctl: &Control, h: &mut dyn Handler) -> Report {
    let mut s = Runner {
        rt,
        ctl,
        job,
        w: Inner {
            h,
            rt,
            base: Progress::default(),
            last: Progress::default(),
            target: job.right.clone(),
            expected: HashMap::new(),
            skip_changed: false,
            skip_errors: false,
        },
        report: Report::default(),
        problems: 0,
        questions: 0,
    };
    if s.run().is_err() {
        s.report.stopped = true;
    }
    s.report
}

impl Runner<'_> {
    fn run(&mut self) -> Flow {
        let job = self.job;
        let copies: Vec<&SyncRow> = job
            .rows
            .iter()
            .filter(|r| matches!(r.action, SyncAction::CopyRight | SyncAction::CopyLeft))
            .collect();
        let deletes: Vec<&SyncRow> = job
            .rows
            .iter()
            .filter(|r| matches!(r.action, SyncAction::DeleteRight | SyncAction::DeleteLeft))
            .collect();
        let deletes = self.without_covered(deletes);
        self.check_roots()?;
        self.check_conflicts(&copies, &deletes)?;
        self.check_targets(&copies, &deletes)?;
        self.copy_phase(&copies)?;
        self.delete_phase(&deletes)
    }

    /// Remove the deletes that the delete of a directory on the same
    /// side does. The preview entries of the directory must contain the
    /// entry. Thus each changed entry gets one question, and a skip
    /// keeps it.
    fn without_covered<'r>(&self, deletes: Vec<&'r SyncRow>) -> Vec<&'r SyncRow> {
        let left = |r: &SyncRow| r.action == SyncAction::DeleteLeft;
        let dirs: HashMap<(bool, &Path), &BTreeMap<PathBuf, Entry>> = deletes
            .iter()
            .filter(|d| {
                let e = if left(d) { &d.left } else { &d.right };
                e.as_ref().is_some_and(|e| e.kind() == EntryKind::Dir)
            })
            .filter_map(|d| {
                let below = self.job.contents.get(&d.path)?;
                Some(((left(d), d.path.as_path()), below))
            })
            .collect();
        if dirs.is_empty() {
            return deletes;
        }
        deletes
            .into_iter()
            .filter(|r| {
                !r.path.ancestors().skip(1).any(|a| {
                    dirs.get(&(left(r), a)).is_some_and(|below| {
                        r.path
                            .strip_prefix(a)
                            .is_ok_and(|rel| below.contains_key(rel))
                    })
                })
            })
            .collect()
    }

    /// Ask the user for a decision after an error. Return true for a
    /// retry. A skip counts in the report.
    fn ask(&mut self, e: &OpError) -> Flow<bool> {
        if self.ctl.is_stopped() {
            return Err(Stop);
        }
        self.questions += 1;
        match self.w.error(e) {
            ErrorChoice::Retry => Ok(true),
            ErrorChoice::Skip | ErrorChoice::SkipAll => {
                self.report.skipped += 1;
                Ok(false)
            }
            ErrorChoice::Stop => Err(Stop),
        }
    }

    /// Add the report of an engine call. A stop of the engine stops the
    /// job.
    fn merge(&mut self, r: Report) -> Flow {
        self.w.end_group();
        self.report.done += r.done;
        self.report.skipped += r.skipped;
        if r.stopped { Err(Stop) } else { Ok(()) }
    }

    /// Refuse two roots where one contains the other. A copy or a
    /// delete can then change the source. Refuse a local root that is
    /// gone or that is not a directory. The check uses the paths of
    /// the panels and, for local files, the paths with resolved links.
    fn check_roots(&mut self) -> Flow {
        let job = self.job;
        let mut resolved = Vec::new();
        for root in [&job.left, &job.right] {
            // A search tab or the stash shows a list, not a directory. A
            // path in it is not the path of a file.
            if root.vfs.search().is_some() {
                let e = OpError::Io {
                    op: "synchronize",
                    path: root.path.clone(),
                    source: io::Error::other("a result tab or the stash is not a directory"),
                };
                self.w.error(&e);
                return Err(Stop);
            }
            let a = root.local_anchor();
            if !a.is_local() {
                if root.is_remote() {
                    self.check_remote_root(root)?;
                }
                resolved.push(None);
                continue;
            }
            // A local root that is gone stops the job. Without the root,
            // the plan is not correct, and the check below is not
            // possible.
            // A local root must be a directory. The root of an archive is
            // in the archive file, thus its local file is not a directory.
            let resolve = std::fs::canonicalize(&a.path).and_then(|p| {
                if root.is_local() && !std::fs::metadata(&p)?.is_dir() {
                    return Err(io::Error::other("it is not a directory"));
                }
                Ok(p)
            });
            match resolve {
                Ok(p) => resolved.push(Some(Location::local(p))),
                Err(e) => {
                    self.w.error(&OpError::io("read", &a.path)(e));
                    return Err(Stop);
                }
            }
        }
        let overlap = if roots_overlap(&job.left, &job.right) {
            Some(true)
        } else {
            match (&resolved[0], &resolved[1]) {
                (Some(a), Some(b)) if roots_overlap(a, b) => Some(true),
                (Some(a), Some(b)) => same_tree(&a.path, &b.path),
                _ => Some(false),
            }
        };
        let text = match overlap {
            Some(false) => return Ok(()),
            Some(true) => "one directory contains the other",
            // Without proof that the roots are separate, the job does
            // not start. A bind mount can hide an overlap.
            None => {
                "the overlap check is not possible: /proc/self/mountinfo is not available, or the visible mount of a root is not known"
            }
        };
        let e = OpError::Io {
            op: "synchronize",
            path: job.left.path.clone(),
            source: io::Error::other(format!(
                "{text}: {} and {}",
                job.left.display(),
                job.right.display()
            )),
        };
        self.w.error(&e);
        Err(Stop)
    }

    /// Refuse a remote root that is gone or that is not a directory.
    /// Without the root, the plan is not correct.
    fn check_remote_root(&mut self, root: &Location) -> Flow {
        let e = match self.rt.block_on(root.vfs.metadata(&root.path)) {
            Ok(e) if e.is_dir_like() => return Ok(()),
            Ok(_) => OpError::Io {
                op: "read",
                path: root.path.clone(),
                source: io::Error::other("it is not a directory"),
            },
            Err(e) => vfs_error("read", &root.path)(e),
        };
        self.w.error(&e);
        Err(Stop)
    }

    /// Refuse a plan with a delete of a directory and a copy into the
    /// same directory. The delete runs after the copy and removes it.
    fn check_conflicts(&mut self, copies: &[&SyncRow], deletes: &[&SyncRow]) -> Flow {
        // Only a delete of a directory can remove a copy. The index has
        // the side and the path of each such delete.
        let dirs: HashMap<(bool, &Path), &SyncRow> = deletes
            .iter()
            .filter(|d| {
                let e = if d.action == SyncAction::DeleteLeft {
                    &d.left
                } else {
                    &d.right
                };
                e.as_ref().is_none_or(|e| e.kind() == EntryKind::Dir)
            })
            .map(|d| ((d.action == SyncAction::DeleteLeft, d.path.as_path()), *d))
            .collect();
        let mut found = None;
        if !dirs.is_empty() {
            for (i, c) in copies.iter().enumerate() {
                if i % 4096 == 0 && self.ctl.is_stopped() {
                    return Err(Stop);
                }
                let left = c.action == SyncAction::CopyLeft;
                if let Some(d) = c
                    .path
                    .ancestors()
                    .skip(1)
                    .find_map(|a| dirs.get(&(left, a)))
                    .filter(|d| delete_undoes_copy(d, c))
                {
                    found = Some((*d, *c));
                    break;
                }
            }
        }
        if self.ctl.is_stopped() {
            return Err(Stop);
        }
        let Some((d, c)) = found else {
            return Ok(());
        };
        let e = OpError::Io {
            op: "synchronize",
            path: c.path.clone(),
            source: io::Error::other(format!(
                "the plan deletes {} after the copy into it",
                d.path.display()
            )),
        };
        self.w.error(&e);
        Err(Stop)
    }

    /// Refuse a side that the job cannot write. An archive is such a side.
    fn check_targets(&mut self, copies: &[&SyncRow], deletes: &[&SyncRow]) -> Flow {
        let job = self.job;
        let to_right = copies.iter().any(|r| r.action == SyncAction::CopyRight)
            || deletes.iter().any(|r| r.action == SyncAction::DeleteRight);
        let to_left = copies.iter().any(|r| r.action == SyncAction::CopyLeft)
            || deletes.iter().any(|r| r.action == SyncAction::DeleteLeft);
        for (used, loc) in [(to_right, &job.right), (to_left, &job.left)] {
            if used && !loc.is_local() && !loc.vfs.is_writable() {
                let e = OpError::Io {
                    op: "write",
                    path: loc.path.clone(),
                    source: io::Error::other("the target cannot change, for example an archive"),
                };
                self.w.error(&e);
                return Err(Stop);
            }
        }
        Ok(())
    }

    fn copy_phase(&mut self, copies: &[&SyncRow]) -> Flow {
        let job = self.job;
        let mut groups: BTreeMap<(bool, PathBuf), Vec<&SyncRow>> = BTreeMap::new();
        for r in copies {
            let parent = r.path.parent().map(Path::to_path_buf).unwrap_or_default();
            let to_right = r.action == SyncAction::CopyRight;
            groups.entry((to_right, parent)).or_default().push(r);
        }
        for ((to_right, parent), rows) in groups {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let (src_root, dst_root) = if to_right {
                (&job.left, &job.right)
            } else {
                (&job.right, &job.left)
            };
            let dest = at(dst_root, &parent);
            let sources: Vec<Location> = rows.iter().map(|r| src_root.join(&r.path)).collect();
            self.w.target = dst_root.clone();
            self.w.expected = rows
                .iter()
                .filter_map(|r| {
                    let e = if to_right { &r.right } else { &r.left };
                    e.clone().map(|e| (dst_root.join(&r.path).path, e))
                })
                .collect();
            let local_pair = dest.is_local() && src_root.is_local();
            let w = &mut self.w;
            let report = if local_pair {
                let paths: Vec<PathBuf> = sources.iter().map(|l| l.path.clone()).collect();
                let mut opts = Options::new(Mode::Copy);
                opts.check_content = job.verify;
                run_transfer(&paths, &dest.path, opts, self.ctl, w)
            } else if dest.is_local() {
                run_download(self.rt, &sources, &dest.path, Mode::Copy, self.ctl, w)
            } else {
                run_upload(self.rt, &sources, &dest, Mode::Copy, self.ctl, w)
            };
            self.problems += report.skipped;
            let clean = report.skipped == 0 && !report.stopped;
            self.merge(report)?;
            if job.verify && !local_pair && clean {
                for row in &rows {
                    self.verify(&src_root.join(&row.path), &dst_root.join(&row.path))?;
                }
            }
        }
        Ok(())
    }

    /// Compare the BLAKE3 hash of the source and of the target of a copy.
    fn verify(&mut self, src: &Location, dst: &Location) -> Flow {
        let pairs = match self.file_pairs(src, dst)? {
            Some(p) => p,
            None => return Ok(()),
        };
        for (a, b) in pairs {
            loop {
                self.w.note(&b.path);
                let e = match self.same_content(&a, &b) {
                    Ok(true) => break,
                    Ok(false) => OpError::CheckFailed(b.path.clone()),
                    Err(OpError::Stopped) => return Err(Stop),
                    Err(e) => e,
                };
                if !self.ask(&e)? {
                    self.problems += 1;
                    break;
                }
            }
        }
        Ok(())
    }

    /// The files of a copy that the check must read.
    fn file_pairs(
        &mut self,
        src: &Location,
        dst: &Location,
    ) -> Flow<Option<Vec<(Location, Location)>>> {
        let entry = loop {
            match self.rt.block_on(src.vfs.metadata(&src.path)) {
                Ok(e) => break e,
                Err(e) => {
                    if !self.ask(&vfs_error("read", &src.path)(e))? {
                        return Ok(None);
                    }
                }
            }
        };
        match entry.kind() {
            EntryKind::File => Ok(Some(vec![(src.clone(), dst.clone())])),
            EntryKind::Dir => {
                let tree = loop {
                    let opts = WalkOptions::default();
                    match self
                        .rt
                        .block_on(walk(Arc::clone(&src.vfs), &src.path, &opts, self.ctl))
                    {
                        Ok(t) => break t,
                        Err(OpError::Stopped) => return Err(Stop),
                        Err(e) => {
                            if !self.ask(&e)? {
                                return Ok(None);
                            }
                        }
                    }
                };
                Ok(Some(
                    tree.entries
                        .iter()
                        .filter(|(_, e)| e.kind() == EntryKind::File)
                        .map(|(p, _)| (src.join(p), dst.join(p)))
                        .collect(),
                ))
            }
            _ => Ok(None),
        }
    }

    fn same_content(&self, a: &Location, b: &Location) -> Result<bool, OpError> {
        Ok(self.hash(a)? == self.hash(b)?)
    }

    fn hash(&self, loc: &Location) -> Result<blake3::Hash, OpError> {
        let mut reader = self
            .rt
            .block_on(loc.vfs.open_read(&loc.path))
            .map_err(vfs_error("read", &loc.path))?;
        let mut hasher = blake3::Hasher::new();
        let mut buf = vec![0u8; BUFFER];
        loop {
            if self.ctl.is_stopped() {
                return Err(OpError::Stopped);
            }
            let n = self
                .rt
                .block_on(reader.read(&mut buf))
                .map_err(OpError::io("read", &loc.path))?;
            if n == 0 {
                return Ok(hasher.finalize());
            }
            hasher.update(&buf[..n]);
        }
    }

    fn delete_phase(&mut self, deletes: &[&SyncRow]) -> Flow {
        if deletes.is_empty() {
            return Ok(());
        }
        if self.problems > 0 && !self.w.confirm_delete(self.problems) {
            return Err(Stop);
        }
        let job = self.job;
        for row in deletes {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let (root, walked) = if row.action == SyncAction::DeleteLeft {
                (&job.left, &row.left)
            } else {
                (&job.right, &row.right)
            };
            let Some(walked) = walked else {
                continue;
            };
            self.w.target = root.clone();
            self.w.expected.clear();
            self.w.note(&root.join(&row.path).path);
            if walked.kind() == EntryKind::Dir {
                // The walk follows a link at its root. Thus check that the
                // directory is still a directory and not a link.
                let top = root.join(&row.path);
                if let Check::Go = self.recheck_kind(&top, walked)? {
                    self.delete_dir(root, &row.path, walked)?;
                }
            } else {
                self.delete_files(root, vec![(row.path.clone(), walked.clone())], None)?;
            }
        }
        Ok(())
    }

    /// Delete the entries of a directory that the tree walk finds with
    /// the filter. Then remove the directories that are empty. `walked`
    /// is the state of the directory that the user approved.
    fn delete_dir(&mut self, root: &Location, rel: &Path, walked: &Entry) -> Flow {
        let top = at(root, rel);
        // A preview without subdirectories has no entries below the
        // directory. Then no entry below it is approved, and the job
        // does not read the tree below it.
        let empty = BTreeMap::new();
        let preview = self.job.contents.get(rel).unwrap_or(&empty);
        if preview.is_empty() {
            // The user saw no entry below the directory, but it has
            // entries, also entries that the filter excludes. The
            // directory stays. Count it as a skip. A read error gives
            // the error question. The job does not change the content
            // of the directory. Thus its time must stay as in the preview.
            let walked = Some(walked.clone());
            loop {
                match self.dir_state(&top) {
                    Ok(DirState::Empty) => {
                        return self.remove_empty_dir(root, rel, true, walked, None);
                    }
                    // Another program removed the directory. The job
                    // skipped nothing. A remote listing that gives
                    // `NotFound` does not prove it: `remove_empty_dir`
                    // tries the remove.
                    Ok(DirState::Gone) if top.is_local() => return Ok(()),
                    Ok(DirState::Gone) => {
                        return self.remove_empty_dir(root, rel, true, walked, None);
                    }
                    Ok(DirState::Full) => {
                        self.report.skipped += 1;
                        return Ok(());
                    }
                    Err(e) => {
                        if !self.ask(&e)? {
                            return Ok(());
                        }
                    }
                }
            }
        }
        let opts = WalkOptions {
            subdirs: true,
            ..self.job.walk.clone()
        };
        let tree = loop {
            match self
                .rt
                .block_on(walk(Arc::clone(&top.vfs), &top.path, &opts, self.ctl))
            {
                Ok(t) => break t,
                Err(OpError::Stopped) => return Err(Stop),
                Err(e) => {
                    if !self.ask(&e)? {
                        return Ok(());
                    }
                }
            }
        };
        // The preview gives the entries that the user approved. An entry
        // that another program added after the preview stays. A changed
        // entry gets the question of `recheck`.
        let mut files = Vec::new();
        for (p, now) in &tree.entries {
            if now.kind() == EntryKind::Dir {
                continue;
            }
            // An entry that is not in the preview stays. It is not a
            // skip: the user saw no question for it.
            if let Some(walked) = preview.get(p) {
                files.push((rel.join(p), walked.clone()));
            }
        }
        // The approved state of each directory. The job compares it before
        // the remove of the directory, because another program can
        // replace a directory during an error question. A remove in a
        // directory changes its time. Thus the job reads the state of the
        // directory again after each remove that the job did in it, but
        // only when the directory had its approved state just before the
        // remove. Another program can replace the directory between the
        // check and the read.
        let mut st = TreeState {
            approved: preview
                .iter()
                .filter(|(_, e)| e.kind() == EntryKind::Dir)
                .map(|(p, e)| (p.clone(), e.clone()))
                .collect(),
            changed: BTreeSet::new(),
        };
        st.approved.insert(PathBuf::new(), walked.clone());
        self.delete_files(root, files, Some((&top, rel, &mut st)))?;
        // A child path is greater than its parent path. Thus the reverse
        // order removes the content before its directory.
        // A directory must be a directory in the preview too. A file of
        // the preview that is now a directory gives an error and stays.
        let dirs: Vec<&PathBuf> = tree
            .entries
            .iter()
            .rev()
            .filter(|(_, e)| e.kind() == EntryKind::Dir)
            .map(|(p, _)| p)
            .collect();
        for p in dirs {
            match preview.get(p) {
                // Not in the preview: another program made it.
                None => continue,
                Some(e) if e.kind() == EntryKind::Dir => {}
                Some(_) => {
                    // A retry cannot change the type, thus the job asks
                    // only one time. The entry stays.
                    self.ask(&OpError::SourceChanged(top.join(p).path))?;
                    continue;
                }
            }
            let done = self.report.done;
            let expected = st.approved.get(p).cloned();
            self.remove_empty_dir(
                root,
                &rel.join(p),
                false,
                expected,
                Some((&top, rel, &mut st)),
            )?;
            if self.report.done > done
                && let Some(parent) = p.parent()
            {
                self.read_approved(&top, parent, &mut st);
            }
        }
        let expected = st.approved.remove(Path::new(""));
        self.remove_empty_dir(root, rel, false, expected, None)
    }

    /// Compare the parent of `top/p` with its approved state, just before
    /// a remove in it. A parent that another program changed keeps its old
    /// approved state. Then the check before the remove of the parent
    /// asks, also when another program replaced it. A parent with new
    /// entries is not empty and stays without a question.
    fn check_parent(&self, top: &Location, st: &mut TreeState, p: &Path) {
        if let Some(parent) = p.parent() {
            self.check_parent_dir(top, st, parent);
        }
    }

    /// Compare the directory `top/parent` with its approved state. A
    /// directory that changed goes into `changed`.
    fn check_parent_dir(&self, top: &Location, st: &mut TreeState, parent: &Path) {
        if st.changed.contains(parent) {
            return;
        }
        let Some(e) = st.approved.get(parent) else {
            return;
        };
        let loc = at(top, parent);
        let now = self.rt.block_on(loc.vfs.metadata(&loc.path));
        if !now.as_ref().is_ok_and(|now| same(e, now)) {
            st.changed.insert(parent.to_path_buf());
        }
    }

    /// Read the state of the directory `top/p` after a remove that the job
    /// did in it. A read error keeps the old state. Then the check before
    /// the remove of the directory asks.
    fn read_approved(&self, top: &Location, p: &Path, st: &mut TreeState) {
        if st.changed.contains(p) {
            return;
        }
        let approved = &mut st.approved;
        let loc = at(top, p);
        match self.rt.block_on(loc.vfs.metadata(&loc.path)) {
            Ok(now) if now.kind() == EntryKind::Dir => {
                if let Some(e) = approved.get_mut(p) {
                    *e = now;
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("sync: cannot read {}: {e}", loc.path.display()),
        }
    }

    /// Read the metadata of a target again, just before a delete.
    ///
    /// When the target changed after the tree walk, ask the user. After
    /// the answer Delete, read the metadata again. A target that changed
    /// during the question gets a new question. `expected` is the last
    /// state that the user approved. The function updates it.
    fn recheck(&mut self, loc: &Location, expected: &mut Entry) -> Flow<Check> {
        loop {
            let Some(now) = self.read_again(loc, expected)? else {
                return Ok(Check::Leave);
            };
            if same(expected, &now) {
                return Ok(Check::Go);
            }
            let path = &loc.path;
            // The question shows the last state that the user saw.
            let seen = &*expected;
            self.questions += 1;
            match self.w.ask_changed(|h| h.delete_changed(path, seen, &now)) {
                ConflictChoice::Overwrite | ConflictChoice::OverwriteAll => *expected = now,
                ConflictChoice::Stop => return Err(Stop),
                _ => {
                    self.report.skipped += 1;
                    return Ok(Check::Leave);
                }
            }
        }
    }

    /// Read the metadata of a target again and check only its type. The
    /// size and the time of a directory change with its content.
    fn recheck_kind(&mut self, loc: &Location, walked: &Entry) -> Flow<Check> {
        Ok(match self.read_again(loc, walked)? {
            Some(_) => Check::Go,
            None => Check::Leave,
        })
    }

    /// Read the metadata of a target again. Give `None` when the target
    /// is gone, when its type changed or when the user skipped an error.
    /// The metadata does not follow links.
    fn read_again(&mut self, loc: &Location, walked: &Entry) -> Flow<Option<Entry>> {
        loop {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let now = match self.rt.block_on(loc.vfs.metadata(&loc.path)) {
                Ok(n) => n,
                Err(VfsError::NotFound(_)) => return Ok(None),
                Err(e) => {
                    if self.ask(&vfs_error("read", &loc.path)(e))? {
                        continue;
                    }
                    return Ok(None);
                }
            };
            if now.kind() != walked.kind() {
                // A delete of a different type can remove a tree.
                if self.ask(&OpError::SourceChanged(loc.path.clone()))? {
                    continue;
                }
                return Ok(None);
            }
            return Ok(Some(now));
        }
    }

    /// Delete files and links. `items` has paths relative to `root`.
    ///
    /// The job checks each entry just before its delete. The delete is
    /// not recursive and does not follow links. Thus a directory that
    /// another program put at the place of a file stays. A question
    /// about one entry cannot make the check of another entry old.
    ///
    /// `tree` gives the top of a tree delete, its path below `root` and
    /// the state of its directories. The job compares a parent with its
    /// approved state before the first remove in it and after each
    /// question. A remove in a parent changes its time. Thus the job reads
    /// the state of the parent again before a question, before it goes to
    /// the next parent and at the end. Each read of metadata can be a
    /// round trip to a server, thus the job does not read the parent for
    /// each file. Another program can replace a parent during the removes
    /// without a question. Then the job does not find the change.
    fn delete_files(
        &mut self,
        root: &Location,
        items: Vec<(PathBuf, Entry)>,
        mut tree: Option<(&Location, &Path, &mut TreeState)>,
    ) -> Flow {
        // The parent of the last file, the number of questions at its last
        // check, and true when the job removed a file in it after the last
        // read of its state.
        let mut cur: Option<(PathBuf, usize, bool)> = None;
        for (rel, mut expected) in items {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let loc = at(root, &rel);
            self.w.note(&loc.path);
            let parent = tree.as_ref().and_then(|(_, top_rel, _)| {
                rel.strip_prefix(top_rel)
                    .ok()?
                    .parent()
                    .map(Path::to_path_buf)
            });
            if let Some((top, _, st)) = tree.as_mut()
                && let Some(q) = &parent
                && cur.as_ref().is_none_or(|(c, _, _)| c != q)
            {
                if let Some((c, _, true)) = &cur {
                    self.read_approved(top, c, st);
                }
                self.check_parent_dir(top, st, q);
                cur = Some((q.clone(), self.questions, false));
            }
            // Check the entry before each try. An error question can take
            // a long time, and another program can change the entry.
            loop {
                if let Check::Leave = self.recheck(&loc, &mut expected)? {
                    // Another program changed the entry or removed it. It
                    // can also have changed the parent.
                    if let (Some((_, _, st)), Some(q)) = (tree.as_mut(), &parent) {
                        st.changed.insert(q.clone());
                    }
                    break;
                }
                if let (Some((top, _, st)), Some((c, asked, dirty))) = (tree.as_mut(), cur.as_mut())
                    && *asked != self.questions
                {
                    if *dirty {
                        // The job asked about this file, and it removed a
                        // file in the parent before the question. Then the
                        // job cannot know if the parent changed because of
                        // its removes or because of another program. A read
                        // now can take a replacement as the approved state.
                        // Thus the remove of the parent asks.
                        st.changed.insert(c.clone());
                        *dirty = false;
                    } else {
                        let c = c.clone();
                        self.check_parent_dir(top, st, &c);
                    }
                    *asked = self.questions;
                }
                let result = if loc.is_local() {
                    remove_rel(&root.path, &rel, false, None, None, None)
                } else {
                    self.rt
                        .block_on(loc.vfs.remove_file(&loc.path))
                        .map_err(vfs_error("remove", &loc.path))
                };
                match result {
                    Ok(()) => {
                        self.report.done += 1;
                        if let Some((_, _, dirty)) = cur.as_mut() {
                            *dirty = true;
                        }
                        break;
                    }
                    Err(e) => {
                        // Read the state of the parent before the question.
                        // The check after the question then finds only
                        // the changes of other programs.
                        if let (Some((top, _, st)), Some((c, _, dirty))) =
                            (tree.as_mut(), cur.as_mut())
                            && *dirty
                        {
                            self.read_approved(top, c, st);
                            *dirty = false;
                        }
                        if !self.ask(&e)? {
                            break;
                        }
                    }
                }
            }
        }
        if let (Some((top, _, st)), Some((c, _, true))) = (tree.as_mut(), &cur) {
            self.read_approved(top, c, st);
        }
        Ok(())
    }

    /// Read the state of a directory. A read error other than "not
    /// found" gives an error.
    fn dir_state(&self, loc: &Location) -> Result<DirState, OpError> {
        // `read_dir` starts a task. It needs the context of the runtime.
        let _guard = self.rt.enter();
        let mut rx = loc.vfs.read_dir(&loc.path, DEFAULT_BATCH);
        loop {
            match self.rt.block_on(rx.recv()) {
                None => return Ok(DirState::Empty),
                Some(Ok(b)) if b.is_empty() => {}
                Some(Ok(_)) => return Ok(DirState::Full),
                Some(Err(VfsError::NotFound(_))) => return Ok(DirState::Gone),
                Some(Err(e)) => return Err(vfs_error("read", &loc.path)(e)),
            }
        }
    }

    /// Remove the directory `root/rel` when it is empty. A directory with
    /// an entry stays. This is not an error, because the filter or the
    /// hidden option can exclude entries. Set `skip` to count a directory
    /// that stays because of an entry as a skip. The flat delete of
    /// `delete_dir` sets it, because it counts a full directory as a skip.
    ///
    /// When `expected` has a value, check the metadata against it before
    /// each try. Another program can replace the directory during an
    /// error question. A changed directory gets the question of
    /// `recheck`. `tree` has the same function as in `delete_files`.
    fn remove_empty_dir(
        &mut self,
        root: &Location,
        rel: &Path,
        skip: bool,
        mut expected: Option<Entry>,
        mut tree: Option<(&Location, &Path, &mut TreeState)>,
    ) -> Flow {
        let loc = at(root, rel);
        loop {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            match self.dir_state(&loc) {
                Ok(DirState::Empty) => {}
                Ok(DirState::Gone) if loc.is_local() => return Ok(()),
                // A remote listing that gives `NotFound` does not prove
                // that the directory is gone, for example after a denied
                // FTP listing. Try the remove. Only its `NotFound` is
                // proof.
                Ok(DirState::Gone) => {}
                Ok(DirState::Full) => {
                    self.report.skipped += usize::from(skip);
                    return Ok(());
                }
                Err(e) => {
                    if !self.ask(&e)? {
                        return Ok(());
                    }
                    continue;
                }
            }
            if let Some(e) = expected.as_mut()
                && let Check::Leave = self.recheck(&loc, e)?
            {
                return Ok(());
            }
            if let Some((top, top_rel, st)) = tree.as_mut()
                && let Ok(p) = rel.strip_prefix(&**top_rel)
            {
                self.check_parent(top, st, p);
            }
            self.w.note(&loc.path);
            let result = if loc.is_local() {
                remove_rel(&root.path, rel, true, None, None, None)
            } else {
                match self.rt.block_on(loc.vfs.remove_dir(&loc.path)) {
                    Err(VfsError::NotFound(_)) => return Ok(()),
                    Err(VfsError::Io { source, .. })
                        if source.kind() == std::io::ErrorKind::NotFound =>
                    {
                        return Ok(());
                    }
                    r => r.map_err(vfs_error("remove", &loc.path)),
                }
            };
            match result {
                Ok(()) => {
                    self.report.done += 1;
                    return Ok(());
                }
                Err(OpError::Io { source, .. })
                    if source.raw_os_error()
                        == Some(rustix::io::Errno::NOTEMPTY.raw_os_error()) =>
                {
                    self.report.skipped += usize::from(skip);
                    return Ok(());
                }
                Err(e) => {
                    // A remote VFS gives no error number for a directory
                    // that is not empty. Read the directory again: an
                    // entry is not an error. A listing that gives
                    // `NotFound` does not prove that the directory is
                    // gone, for example after a denied FTP listing. Then
                    // the job asks about the remove error.
                    if !loc.is_local()
                        && let Ok(DirState::Full) = self.dir_state(&loc)
                    {
                        self.report.skipped += usize::from(skip);
                        return Ok(());
                    }
                    if !self.ask(&e)? {
                        return Ok(());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::compare::Method;
    use crate::ops::{TEMP_PREFIX, TEMP_SUFFIX};
    use crate::sync::{Direction, Filter, SyncOptions, plan};
    use std::fs;
    use std::os::unix::fs::symlink;

    struct Fx {
        l: tempfile::TempDir,
        r: tempfile::TempDir,
        rt: tokio::runtime::Runtime,
    }

    fn fx() -> Fx {
        Fx {
            l: tempfile::tempdir().unwrap(),
            r: tempfile::tempdir().unwrap(),
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap(),
        }
    }

    fn put(root: &Path, rel: &str, data: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    fn opts(direction: Direction, delete: bool) -> SyncOptions {
        SyncOptions {
            method: Method::Size,
            direction,
            delete,
        }
    }

    fn job_for(
        f: &Fx,
        left: Location,
        right: Location,
        o: SyncOptions,
        wo: WalkOptions,
    ) -> SyncJob {
        let ctl = Control::new();
        let tl =
            f.rt.block_on(walk(Arc::clone(&left.vfs), &left.path, &wo, &ctl))
                .unwrap();
        let tr =
            f.rt.block_on(walk(Arc::clone(&right.vfs), &right.path, &wo, &ctl))
                .unwrap();
        let p = plan(&tl, &tr, &o);
        let mut job = p.job(left, right, false, wo);
        // Some tests change the action of a row without an action.
        job.rows = p.rows;
        job
    }

    fn local_job(f: &Fx, o: SyncOptions, wo: WalkOptions) -> SyncJob {
        job_for(
            f,
            Location::local(f.l.path()),
            Location::local(f.r.path()),
            o,
            wo,
        )
    }

    type OnChanged = Box<dyn FnMut(&Path)>;
    type OnError = Box<dyn FnMut(&OpError) -> ErrorChoice>;

    #[derive(Default)]
    struct H {
        log: Vec<PathBuf>,
        conflicts: usize,
        errors: Vec<String>,
        conflict_answer: Option<ConflictChoice>,
        /// The answers to the next questions, from the end.
        conflict_answers: Option<Vec<ConflictChoice>>,
        error_answer: Option<ErrorChoice>,
        delete_answer: bool,
        delete_asked: usize,
        stop_at: Option<(PathBuf, Control)>,
        /// Runs in the question about a changed target.
        on_changed: Option<OnChanged>,
        /// Gives the answer to an error when it has a value.
        on_error: Option<OnError>,
    }

    impl Handler for H {
        fn delete_changed(&mut self, path: &Path, _: &Entry, _: &Entry) -> ConflictChoice {
            if let Some(f) = &mut self.on_changed {
                f(path);
            }
            self.conflict(path, path)
        }
        fn progress(&mut self, p: &Progress) {
            if self.log.last() != Some(&p.current) {
                self.log.push(p.current.clone());
            }
            if let Some((path, ctl)) = &self.stop_at
                && &p.current == path
            {
                ctl.stop();
            }
        }
        fn error(&mut self, e: &OpError) -> ErrorChoice {
            self.errors.push(e.to_string());
            if let Some(f) = &mut self.on_error {
                return f(e);
            }
            self.error_answer.unwrap_or(ErrorChoice::Skip)
        }
        fn conflict(&mut self, _: &Path, _: &Path) -> ConflictChoice {
            self.conflicts += 1;
            if let Some(a) = self.conflict_answers.as_mut().and_then(Vec::pop) {
                return a;
            }
            self.conflict_answer.unwrap_or(ConflictChoice::Stop)
        }
        fn confirm_delete(&mut self, _: usize) -> bool {
            self.delete_asked += 1;
            self.delete_answer
        }
    }

    fn run(f: &Fx, job: &SyncJob, h: &mut H) -> Report {
        run_sync(f.rt.handle(), job, &Control::new(), h)
    }

    fn read(root: &Path, rel: &str) -> Option<String> {
        fs::read_to_string(root.join(rel)).ok()
    }

    fn no_temp_files(dir: &Path) {
        for e in fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            assert!(
                !(name.starts_with(TEMP_PREFIX) && name.ends_with(TEMP_SUFFIX)),
                "temporary file {name}"
            );
            if e.file_type().unwrap().is_dir() {
                no_temp_files(&e.path());
            }
        }
    }

    #[test]
    fn copies_come_before_deletes() {
        let f = fx();
        put(f.l.path(), "a", "new");
        put(f.l.path(), "same", "1234");
        put(f.l.path(), "changed", "longer new data");
        put(f.r.path(), "same", "1234");
        put(f.r.path(), "changed", "old");
        put(f.r.path(), "extra", "x");
        put(f.r.path(), "extra_dir/x", "x");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped);
        assert_eq!(read(f.r.path(), "a").as_deref(), Some("new"));
        assert_eq!(
            read(f.r.path(), "changed").as_deref(),
            Some("longer new data")
        );
        assert!(!f.r.path().join("extra").exists());
        assert!(!f.r.path().join("extra_dir").exists());
        // The target did not change, thus the replacement needs no question.
        assert_eq!((h.conflicts, h.delete_asked, h.errors.len()), (0, 0, 0));
        let last_copy = h
            .log
            .iter()
            .rposition(|p| p.starts_with(f.l.path()))
            .unwrap();
        let first_delete = h
            .log
            .iter()
            .position(|p| p.starts_with(f.r.path()) && p.to_string_lossy().contains("extra"))
            .unwrap();
        assert!(last_copy < first_delete, "{:?}", h.log);
        no_temp_files(f.r.path());
    }

    #[test]
    fn target_that_changed_before_a_replacement_asks() {
        for (answer, want) in [
            (ConflictChoice::Skip, "changed by someone else"),
            (ConflictChoice::Overwrite, "new"),
        ] {
            let f = fx();
            put(f.l.path(), "f", "new");
            put(f.r.path(), "f", "old data");
            let job = local_job(
                &f,
                opts(Direction::LeftToRight, false),
                WalkOptions::default(),
            );
            put(f.r.path(), "f", "changed by someone else");
            let mut h = H {
                conflict_answer: Some(answer),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            assert_eq!(h.conflicts, 1);
            assert_eq!(read(f.r.path(), "f").as_deref(), Some(want));
            assert_eq!(rep.skipped, usize::from(answer == ConflictChoice::Skip));
            no_temp_files(f.r.path());
        }
    }

    #[test]
    fn target_that_changed_before_a_delete_asks() {
        for (answer, kept) in [
            (ConflictChoice::Skip, true),
            (ConflictChoice::SkipAll, true),
            (ConflictChoice::Overwrite, false),
            (ConflictChoice::Stop, true),
        ] {
            let f = fx();
            put(f.r.path(), "extra", "x");
            let job = local_job(
                &f,
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            put(f.r.path(), "extra", "x is longer now");
            let mut h = H {
                conflict_answer: Some(answer),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            assert_eq!(h.conflicts, 1);
            assert_eq!(f.r.path().join("extra").exists(), kept, "{answer:?}");
            assert_eq!(rep.stopped, answer == ConflictChoice::Stop);
        }
    }

    #[test]
    fn target_of_a_different_type_is_not_deleted() {
        let f = fx();
        put(f.r.path(), "x", "file");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        fs::remove_file(f.r.path().join("x")).unwrap();
        put(f.r.path(), "x/inner", "precious");
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert_eq!(h.errors.len(), 1);
        assert_eq!(rep.skipped, 1);
        assert_eq!(read(f.r.path(), "x/inner").as_deref(), Some("precious"));
    }

    #[test]
    fn no_delete_after_a_failed_copy_unless_the_user_agrees() {
        for agree in [false, true] {
            let f = fx();
            put(f.l.path(), "a", "new");
            put(f.r.path(), "extra", "x");
            let job = local_job(
                &f,
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            // The source is gone: the copy fails and the user skips it.
            fs::remove_file(f.l.path().join("a")).unwrap();
            let mut h = H {
                delete_answer: agree,
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            assert_eq!(h.delete_asked, 1);
            assert!(!h.errors.is_empty());
            assert_eq!(f.r.path().join("extra").exists(), !agree);
            assert_eq!(rep.stopped, !agree);
        }
    }

    #[test]
    fn skipped_copy_asks_before_the_deletes() {
        let f = fx();
        put(f.l.path(), "f", "new");
        put(f.r.path(), "f", "old data");
        put(f.r.path(), "extra", "x");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        put(f.r.path(), "f", "changed by someone else");
        let mut h = H {
            conflict_answer: Some(ConflictChoice::Skip),
            ..H::default()
        };
        let rep = run(&f, &job, &mut h);
        assert_eq!(h.delete_asked, 1);
        assert!(rep.stopped);
        assert!(f.r.path().join("extra").exists());
    }

    #[test]
    fn delete_does_not_follow_links() {
        let f = fx();
        let out = tempfile::tempdir().unwrap();
        put(out.path(), "keep/file", "precious");
        put(f.r.path(), "d/plain", "x");
        symlink(out.path().join("keep"), f.r.path().join("d/dirlink")).unwrap();
        symlink(out.path().join("keep/file"), f.r.path().join("d/filelink")).unwrap();
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped);
        assert!(!f.r.path().join("d").exists());
        assert_eq!(read(out.path(), "keep/file").as_deref(), Some("precious"));
    }

    #[test]
    fn file_copy_over_a_directory_keeps_the_directory_content() {
        let f = fx();
        put(f.l.path(), "x", "file");
        put(f.r.path(), "x/inner", "precious");
        let mut job = local_job(&f, opts(Direction::Both, false), WalkOptions::default());
        let row = job
            .rows
            .iter_mut()
            .find(|r| r.path == Path::new("x"))
            .unwrap();
        row.action = SyncAction::CopyRight;
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert_eq!((rep.skipped, h.errors.len()), (1, 1));
        assert_eq!(read(f.r.path(), "x/inner").as_deref(), Some("precious"));
    }

    #[test]
    fn remote_directory_that_became_a_link_is_not_followed() {
        use crate::remote::test_server::{SftpOptions, SftpServer};
        use crate::remote::{Prompter, RemoteUrl, SecretKind, SftpConfig, SftpVfs};
        use std::time::Duration;

        struct Accept;
        #[async_trait::async_trait]
        impl Prompter for Accept {
            async fn confirm_host_key(&self, _: &str, _: u16, _: &str, _: &str) -> bool {
                true
            }
            async fn ask_secret(&self, _: SecretKind, _: &str) -> Option<String> {
                Some("test".into())
            }
        }

        let f = fx();
        let out = tempfile::tempdir().unwrap();
        put(out.path(), "file", "precious");
        put(f.r.path(), "d/file", "x");
        let (_server, vfs) = f.rt.block_on(async {
            let server = SftpServer::start(SftpOptions::new(f.r.path()))
                .await
                .unwrap();
            let url =
                RemoteUrl::parse(&format!("sftp://test@127.0.0.1:{}", server.addr.port())).unwrap();
            let mut cfg = SftpConfig::new(url, None);
            cfg.known_hosts = f.l.path().join("known_hosts");
            cfg.default_keys = Vec::new();
            cfg.use_agent = false;
            cfg.timeout = Duration::from_secs(5);
            let vfs = SftpVfs::connect(cfg, Arc::new(Accept)).await.unwrap();
            (server, vfs)
        });
        fs::remove_file(f.l.path().join("known_hosts")).ok();
        let right = Location::new(Arc::new(vfs), "/");
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            right,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        fs::remove_dir_all(f.r.path().join("d")).unwrap();
        symlink(out.path(), f.r.path().join("d")).unwrap();
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert_eq!(read(out.path(), "file").as_deref(), Some("precious"));
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert_eq!(rep.skipped, 1);
    }

    #[test]
    fn directory_that_became_a_link_is_not_followed() {
        let f = fx();
        let out = tempfile::tempdir().unwrap();
        put(out.path(), "file", "precious");
        put(f.r.path(), "d/file", "x");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        fs::remove_dir_all(f.r.path().join("d")).unwrap();
        symlink(out.path(), f.r.path().join("d")).unwrap();
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert_eq!(read(out.path(), "file").as_deref(), Some("precious"));
        assert_eq!(h.errors.len(), 1);
        assert_eq!(rep.skipped, 1);
    }

    #[test]
    fn filtered_and_hidden_files_survive_a_directory_delete() {
        let f = fx();
        for p in [
            "d/a.txt",
            "d/b.log",
            "d/.hidden.txt",
            "d/sub/c.txt",
            "d/sub/e.log",
            "d2/s/z.txt",
            "d3/.cfg/x.txt",
        ] {
            put(f.r.path(), p, "x");
        }
        let wo = WalkOptions {
            subdirs: true,
            hidden: false,
            filter: Filter::new("*.txt").unwrap(),
        };
        let job = local_job(&f, opts(Direction::LeftToRight, true), wo);
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped);
        let r = f.r.path();
        assert!(!r.join("d/a.txt").exists());
        assert!(!r.join("d/sub/c.txt").exists());
        assert!(r.join("d/b.log").exists());
        assert!(r.join("d/.hidden.txt").exists());
        assert!(r.join("d/sub/e.log").exists());
        // A directory with only deleted content goes bottom-up.
        assert!(!r.join("d2").exists());
        // A hidden directory stays with its content, and so does its parent.
        assert!(r.join("d3/.cfg/x.txt").exists());
        assert_eq!(h.errors.len(), 0);
    }

    #[test]
    fn all_files_allowed_removes_the_directory() {
        let f = fx();
        put(f.r.path(), "d/a", "x");
        put(f.r.path(), "d/.h", "x");
        put(f.r.path(), "d/s/b", "x");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        let rep = run(&f, &job, &mut H::default());
        assert!(!rep.stopped);
        assert!(!f.r.path().join("d").exists());
    }

    #[test]
    fn stop_in_the_middle_leaves_complete_files_and_no_temp_files() {
        let f = fx();
        for n in ["a", "b", "c"] {
            put(f.l.path(), n, &format!("data of {n}"));
        }
        put(f.r.path(), "extra", "x");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        let ctl = Control::new();
        let mut h = H {
            stop_at: Some((f.l.path().join("b"), ctl.clone())),
            ..H::default()
        };
        let rep = run_sync(f.rt.handle(), &job, &ctl, &mut h);
        assert!(rep.stopped);
        assert_eq!(read(f.r.path(), "a").as_deref(), Some("data of a"));
        assert!(!f.r.path().join("b").exists());
        assert!(!f.r.path().join("c").exists());
        // The deletes do not run after a stop.
        assert!(f.r.path().join("extra").exists());
        no_temp_files(f.r.path());
        for n in ["a", "b", "c"] {
            assert_eq!(read(f.l.path(), n), Some(format!("data of {n}")));
        }
    }

    #[test]
    fn stop_before_an_overwrite_keeps_the_old_file() {
        let f = fx();
        put(f.l.path(), "f", "the new content is longer");
        put(f.r.path(), "f", "old");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, false),
            WalkOptions::default(),
        );
        let ctl = Control::new();
        let mut h = H {
            stop_at: Some((f.l.path().join("f"), ctl.clone())),
            ..H::default()
        };
        let rep = run_sync(f.rt.handle(), &job, &ctl, &mut h);
        assert!(rep.stopped);
        assert_eq!(read(f.r.path(), "f").as_deref(), Some("old"));
        no_temp_files(f.r.path());
    }

    #[test]
    fn both_directions_copy_the_right_way() {
        let f = fx();
        put(f.l.path(), "only_left", "l");
        put(f.r.path(), "only_right", "r");
        put(f.l.path(), "sub/x", "x");
        let job = local_job(&f, opts(Direction::Both, false), WalkOptions::default());
        let rep = run(&f, &job, &mut H::default());
        assert!(!rep.stopped);
        assert_eq!(read(f.r.path(), "only_left").as_deref(), Some("l"));
        assert_eq!(read(f.l.path(), "only_right").as_deref(), Some("r"));
        assert_eq!(read(f.r.path(), "sub/x").as_deref(), Some("x"));
    }

    fn zip_with(path: &Path, name: &str, data: &[u8]) -> Location {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        z.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(data).unwrap();
        z.finish().unwrap();
        let vfs = crate::ArchiveVfs::new(Location::local(path));
        Location::new(Arc::new(vfs), "/")
    }

    #[test]
    fn archive_is_never_a_target() {
        let f = fx();
        let zip = f.l.path().join("x.zip");
        let archive = zip_with(&zip, "in_zip", b"hello");
        put(f.r.path(), "other", "x");
        let wo = WalkOptions::default();
        let job = job_for(
            &f,
            Location::local(f.r.path()),
            archive,
            opts(Direction::LeftToRight, true),
            wo,
        );
        assert!(!job.rows.is_empty());
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(rep.stopped);
        assert_eq!(h.errors.len(), 1);
        assert_eq!(rep.done, 0);
        assert!(f.r.path().join("other").exists());
        assert!(zip.exists());
    }

    #[test]
    fn archive_as_source_with_verify() {
        let f = fx();
        let archive = zip_with(&f.l.path().join("x.zip"), "in_zip", b"hello");
        let mut job = job_for(
            &f,
            archive,
            Location::local(f.r.path()),
            opts(Direction::LeftToRight, false),
            WalkOptions::default(),
        );
        job.verify = true;
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped);
        assert_eq!((rep.skipped, h.errors.len()), (0, 0));
        assert_eq!(read(f.r.path(), "in_zip").as_deref(), Some("hello"));
        no_temp_files(f.r.path());
    }

    // Issue 74: an archive root that is gone after the preview stops the
    // job before the first change.
    #[test]
    fn archive_root_that_is_gone_stops_before_the_copies() {
        let f = fx();
        let zip = f.l.path().join("x.zip");
        let archive = zip_with(&zip, "in_zip", b"hello");
        put(f.r.path(), "other", "x");
        let job = job_for(
            &f,
            archive,
            Location::local(f.r.path()),
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        assert!(job.rows.iter().any(|r| r.action == SyncAction::CopyRight));
        fs::remove_file(&zip).unwrap();
        let before = snapshot(f.r.path());
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(rep.stopped);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert_eq!((rep.done, rep.skipped), (0, 0));
        assert!(h.log.is_empty(), "{:?}", h.log);
        assert_eq!(snapshot(f.r.path()), before);
    }

    #[test]
    fn rows_with_no_action_do_nothing() {
        let f = fx();
        put(f.l.path(), "a", "1");
        put(f.r.path(), "a", "2");
        let o = opts(Direction::Both, false);
        let job = local_job(&f, o, WalkOptions::default());
        // The size is equal, thus there is no row with an action.
        let rep = run(&f, &job, &mut H::default());
        assert_eq!(rep, Report::default());
    }

    /// List all paths below `root`, for a check that nothing changed.
    fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut todo = vec![root.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                let m = fs::symlink_metadata(&p).unwrap();
                if m.is_dir() {
                    todo.push(p.clone());
                    out.push((p, Vec::new()));
                } else if m.is_file() {
                    let data = fs::read(&p).unwrap();
                    out.push((p, data));
                } else {
                    out.push((p, Vec::new()));
                }
            }
        }
        out.sort();
        out
    }

    // Issue 16: roots where one contains the other. The job refuses the
    // plan before it writes or deletes. Both nesting directions and a
    // nesting through a link.
    #[test]
    fn overlapping_roots_are_refused() {
        let f = fx();
        let t = f.l.path().join("test");
        put(&t, "source/a.txt", "a");
        symlink(&t, f.l.path().join("link")).unwrap();
        let cases = [
            (t.join("source"), t.clone(), Direction::LeftToRight),
            (t.clone(), t.join("source"), Direction::LeftToRight),
            (t.join("source"), t.clone(), Direction::RightToLeft),
            (
                t.join("source"),
                f.l.path().join("link"),
                Direction::LeftToRight,
            ),
        ];
        for (l, r, dir) in cases {
            let job = job_for(
                &f,
                Location::local(&l),
                Location::local(&r),
                opts(dir, true),
                WalkOptions::default(),
            );
            assert!(
                job.rows.iter().any(|r| r.action != SyncAction::None),
                "{l:?} {r:?}"
            );
            let before = snapshot(f.l.path());
            let mut h = H::default();
            let rep = run(&f, &job, &mut h);
            assert!(rep.stopped, "{l:?} {r:?}");
            assert_eq!(h.errors.len(), 1, "{l:?} {r:?}: {:?}", h.errors);
            assert!(h.errors[0].contains("contains"), "{:?}", h.errors);
            assert_eq!(snapshot(f.l.path()), before, "{l:?} {r:?}");
        }
    }

    // Issue 16: separate roots below one parent still sync.
    #[test]
    fn separate_roots_below_one_parent_sync() {
        let f = fx();
        let t = f.l.path().join("test");
        put(&t, "a/x", "x");
        put(&t, "ab/y", "y");
        let job = job_for(
            &f,
            Location::local(t.join("a")),
            Location::local(t.join("ab")),
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped, "{:?}", h.errors);
        assert_eq!(read(&t, "ab/x").as_deref(), Some("x"));
        assert!(!t.join("ab/y").exists());
    }

    // Issue 18: a plan with a delete of a directory and a copy into it.
    // The job refuses it before a write. The order of the rows has no
    // effect.
    #[test]
    fn delete_of_a_copy_target_is_refused() {
        for (reverse, direction) in [
            (false, Direction::LeftToRight),
            (true, Direction::LeftToRight),
            (false, Direction::Both),
        ] {
            let f = fx();
            put(f.l.path(), "sub/a.txt", "a");
            put(f.r.path(), "sub/keep", "k");
            put(f.l.path(), "sub/keep", "k");
            let mut job = local_job(&f, opts(direction, false), WalkOptions::default());
            let sub = job
                .rows
                .iter_mut()
                .find(|r| r.path == Path::new("sub"))
                .unwrap();
            sub.action = SyncAction::DeleteRight;
            assert!(job.rows.iter().any(|r| r.action == SyncAction::CopyRight));
            if reverse {
                job.rows.reverse();
            }
            let before = snapshot(f.r.path());
            let mut h = H::default();
            let rep = run(&f, &job, &mut h);
            assert!(rep.stopped, "{reverse}");
            assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
            assert_eq!(snapshot(f.r.path()), before, "{reverse}");
        }
    }

    // Issue 17: a file that another program adds below a deleted
    // directory after the preview stays. An edited file needs a new
    // approval. Skip and Stop keep it. Delete removes only the edited
    // file.
    #[test]
    fn directory_delete_keeps_entries_added_after_the_preview() {
        for (answer, edit_kept) in [
            (ConflictChoice::Skip, true),
            (ConflictChoice::Stop, true),
            (ConflictChoice::Overwrite, false),
        ] {
            let f = fx();
            put(f.r.path(), "extra/old.txt", "old");
            put(f.r.path(), "extra/edit.txt", "e");
            put(f.r.path(), "extra/deep/old", "o");
            let job = local_job(
                &f,
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            put(f.r.path(), "extra/new.txt", "new");
            put(f.r.path(), "extra/deep/new", "new");
            put(f.r.path(), "extra/made/n", "new");
            put(f.r.path(), "extra/edit.txt", "edited after the preview");
            let mut h = H {
                conflict_answer: Some(answer),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            let r = f.r.path();
            assert_eq!(h.conflicts, 1, "{answer:?}");
            assert_eq!(rep.stopped, answer == ConflictChoice::Stop);
            for n in ["extra/new.txt", "extra/deep/new", "extra/made/n"] {
                assert_eq!(read(r, n).as_deref(), Some("new"), "{answer:?}: {n}");
            }
            assert_eq!(r.join("extra/edit.txt").exists(), edit_kept, "{answer:?}");
            if answer != ConflictChoice::Stop {
                assert!(!r.join("extra/old.txt").exists(), "{answer:?}");
                assert!(!r.join("extra/deep/old").exists(), "{answer:?}");
            }
        }
    }

    // Issue 31: a preview without subdirectories shows no entry below a
    // directory. The delete of the directory removes no entry that the
    // preview did not show. An empty directory goes.
    #[test]
    fn directory_delete_without_subdirectories_keeps_unseen_entries() {
        let f = fx();
        put(f.r.path(), "extra/old.txt", "old");
        fs::create_dir(f.r.path().join("empty")).unwrap();
        let wo = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let job = local_job(&f, opts(Direction::LeftToRight, true), wo);
        assert!(
            job.rows
                .iter()
                .any(|r| r.path == Path::new("extra") && r.action == SyncAction::DeleteRight)
        );
        put(f.r.path(), "extra/new.txt", "new");
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        let r = f.r.path();
        assert!(!rep.stopped, "{:?}", h.errors);
        assert_eq!(read(r, "extra/new.txt").as_deref(), Some("new"));
        assert_eq!(read(r, "extra/old.txt").as_deref(), Some("old"));
        assert!(!r.join("empty").exists());
        assert_eq!((rep.skipped, h.errors.len()), (1, 0));
    }

    // Issue 78: without subdirectories, a directory with a child that
    // the filter excludes stays and counts as a skip.
    #[test]
    fn flat_directory_delete_counts_a_filtered_child() {
        let f = fx();
        fs::create_dir(f.r.path().join("D")).unwrap();
        let wo = WalkOptions {
            subdirs: false,
            filter: crate::sync::Filter::new("*.txt").unwrap(),
            ..WalkOptions::default()
        };
        let job = local_job(&f, opts(Direction::LeftToRight, true), wo);
        assert!(job.contents[Path::new("D")].is_empty());
        put(f.r.path(), "D/new.bin", "new");
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert_eq!((rep.done, rep.skipped, rep.stopped), (0, 1, false));
        assert_eq!(read(f.r.path(), "D/new.bin").as_deref(), Some("new"));
        assert!(h.errors.is_empty(), "{:?}", h.errors);
    }

    /// A writable VFS on the local disk that records each `read_dir`.
    #[derive(Debug, Default)]
    struct Counting {
        reads: std::sync::Mutex<Vec<PathBuf>>,
    }

    #[async_trait::async_trait]
    impl crate::vfs::Vfs for Counting {
        fn id(&self) -> &str {
            "counting"
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            p: &Path,
            n: usize,
        ) -> tokio::sync::mpsc::Receiver<crate::vfs::VfsResult<Vec<Entry>>> {
            self.reads.lock().unwrap().push(p.to_path_buf());
            crate::vfs::Vfs::read_dir(&crate::vfs::LocalVfs, p, n)
        }
        async fn metadata(&self, p: &Path) -> crate::vfs::VfsResult<Entry> {
            crate::vfs::Vfs::metadata(&crate::vfs::LocalVfs, p).await
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> crate::vfs::VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            crate::vfs::Vfs::open_read(&crate::vfs::LocalVfs, p).await
        }
        async fn remove_dir(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            fs::remove_dir(p).map_err(|source| VfsError::Io {
                path: p.to_path_buf(),
                source,
            })
        }
    }

    // Issue 79: without subdirectories, a delete of a directory does not
    // read below the first level. An empty directory still goes.
    #[test]
    fn flat_directory_delete_reads_only_the_first_level() {
        let f = fx();
        put(f.r.path(), "D/sub/deep/x", "x");
        fs::create_dir(f.r.path().join("E")).unwrap();
        let vfs = Arc::new(Counting::default());
        let wo = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(vfs.clone(), f.r.path()),
            opts(Direction::LeftToRight, true),
            wo,
        );
        vfs.reads.lock().unwrap().clear();
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert_eq!((rep.done, rep.skipped), (1, 1), "{:?}", h.errors);
        assert!(!f.r.path().join("E").exists());
        assert_eq!(read(f.r.path(), "D/sub/deep/x").as_deref(), Some("x"));
        let reads = vfs.reads.lock().unwrap();
        let below = f.r.path().join("D/sub");
        assert!(!reads.iter().any(|p| p.starts_with(&below)), "{reads:?}");
    }

    /// A VFS on the local disk. Its `read_dir` removes the directory
    /// first, as another program can do after the check of its type.
    #[derive(Debug, Default)]
    struct Vanishing;

    #[async_trait::async_trait]
    impl crate::vfs::Vfs for Vanishing {
        fn id(&self) -> &str {
            "vanishing"
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            p: &Path,
            n: usize,
        ) -> tokio::sync::mpsc::Receiver<crate::vfs::VfsResult<Vec<Entry>>> {
            let _ = fs::remove_dir(p);
            crate::vfs::Vfs::read_dir(&crate::vfs::LocalVfs, p, n)
        }
        async fn metadata(&self, p: &Path) -> crate::vfs::VfsResult<Entry> {
            crate::vfs::Vfs::metadata(&crate::vfs::LocalVfs, p).await
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> crate::vfs::VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            crate::vfs::Vfs::open_read(&crate::vfs::LocalVfs, p).await
        }
        async fn remove_dir(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            fs::remove_dir(p).map_err(|source| VfsError::Io {
                path: p.to_path_buf(),
                source,
            })
        }
    }

    // Issue 85: a deleted directory without preview entries that another
    // program removes after the preview is not a skip.
    #[test]
    fn flat_directory_delete_of_a_gone_directory_is_not_a_skip() {
        let f = fx();
        fs::create_dir(f.r.path().join("D")).unwrap();
        let wo = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(Arc::new(Vanishing), f.r.path()),
            opts(Direction::LeftToRight, true),
            wo,
        );
        assert!(job.contents[Path::new("D")].is_empty());
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!f.r.path().join("D").exists());
        assert_eq!((rep.done, rep.skipped, rep.stopped), (0, 0, false));
        assert!(h.errors.is_empty(), "{:?}", h.errors);
    }

    /// A VFS on the local disk. The second `read_dir` of `dir` adds a
    /// file to it first, as another program can do after a check. When
    /// `at_remove` is set, `remove_dir` adds the file instead, after the
    /// last check.
    #[derive(Debug)]
    struct Filling {
        dir: PathBuf,
        reads: std::sync::atomic::AtomicUsize,
        at_remove: bool,
    }

    #[async_trait::async_trait]
    impl crate::vfs::Vfs for Filling {
        fn id(&self) -> &str {
            "filling"
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            p: &Path,
            n: usize,
        ) -> tokio::sync::mpsc::Receiver<crate::vfs::VfsResult<Vec<Entry>>> {
            use std::sync::atomic::Ordering;
            if p == self.dir && !self.at_remove && self.reads.fetch_add(1, Ordering::SeqCst) == 1 {
                fs::write(p.join("late"), "late").unwrap();
            }
            crate::vfs::Vfs::read_dir(&crate::vfs::LocalVfs, p, n)
        }
        async fn metadata(&self, p: &Path) -> crate::vfs::VfsResult<Entry> {
            crate::vfs::Vfs::metadata(&crate::vfs::LocalVfs, p).await
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> crate::vfs::VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            crate::vfs::Vfs::open_read(&crate::vfs::LocalVfs, p).await
        }
        async fn remove_dir(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            if p == self.dir && self.at_remove {
                fs::write(p.join("late"), "late").unwrap();
            }
            fs::remove_dir(p).map_err(|source| VfsError::Io {
                path: p.to_path_buf(),
                source,
            })
        }
        async fn remove_file(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            fs::remove_file(p).map_err(|source| VfsError::Io {
                path: p.to_path_buf(),
                source,
            })
        }
    }

    // Issue 93: a directory without preview entries that gets an entry
    // after the check of `delete_dir` stays and counts as a skip.
    #[test]
    fn flat_directory_delete_counts_a_late_entry_as_a_skip() {
        let f = fx();
        let d = f.r.path().join("D");
        fs::create_dir(&d).unwrap();
        let wo = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let vfs = Arc::new(Filling {
            dir: d.clone(),
            reads: Default::default(),
            at_remove: false,
        });
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(vfs.clone(), f.r.path()),
            opts(Direction::LeftToRight, true),
            wo,
        );
        assert!(job.contents[Path::new("D")].is_empty());
        vfs.reads.store(0, std::sync::atomic::Ordering::SeqCst);
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(d.join("late").exists());
        assert_eq!((rep.done, rep.skipped, rep.stopped), (0, 1, false));
        assert!(h.errors.is_empty(), "{:?}", h.errors);
    }

    // Issue 96: a remote `remove_dir` that finds a new entry gives no
    // error question. The flat delete counts a skip. The tree delete
    // does not.
    #[test]
    fn remote_remove_of_a_directory_with_a_late_entry_asks_nothing() {
        for subdirs in [false, true] {
            let f = fx();
            let d = f.r.path().join("D");
            fs::create_dir(&d).unwrap();
            if subdirs {
                fs::write(d.join("a"), "a").unwrap();
            }
            let wo = WalkOptions {
                subdirs,
                ..WalkOptions::default()
            };
            let vfs = Arc::new(Filling {
                dir: d.clone(),
                reads: Default::default(),
                at_remove: true,
            });
            let job = job_for(
                &f,
                Location::local(f.l.path()),
                Location::new(vfs, f.r.path()),
                opts(Direction::LeftToRight, true),
                wo,
            );
            let mut h = H::default();
            let rep = run(&f, &job, &mut h);
            assert!(h.errors.is_empty(), "{subdirs}: {:?}", h.errors);
            assert_eq!(read(&d, "late").as_deref(), Some("late"));
            assert!(!d.join("a").exists());
            let want = if subdirs { (1, 0) } else { (0, 1) };
            assert_eq!((rep.done, rep.skipped), want, "{subdirs}");
            assert!(!rep.stopped);
        }
    }

    /// A VFS on the local disk. The first `remove_dir` of `dir` fails
    /// with a permission error and keeps the directory. The next
    /// `read_dir` of `dir` then gives `NotFound`, as an FTP server can
    /// do for a denied listing. When `always` is set, each `read_dir` of
    /// `dir` gives `NotFound`, as a real FTP server does. When `sticky`
    /// is set, each `read_dir` of `dir` after the failed remove gives
    /// `NotFound`. When `meta` is set, each `metadata` of `dir` after
    /// the failed remove gives the FTP error of the MLST reply
    /// `550 Permission denied`.
    /// The first `remove_file` of `file` fails with a permission error.
    #[derive(Debug, Default)]
    struct Denied {
        file: PathBuf,
        file_denied: std::sync::atomic::AtomicBool,
        meta: std::sync::atomic::AtomicBool,
        dir: PathBuf,
        denied: std::sync::atomic::AtomicBool,
        hide: std::sync::atomic::AtomicBool,
        always: std::sync::atomic::AtomicBool,
        sticky: std::sync::atomic::AtomicBool,
    }

    #[async_trait::async_trait]
    impl crate::vfs::Vfs for Denied {
        fn id(&self) -> &str {
            "denied"
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            p: &Path,
            n: usize,
        ) -> tokio::sync::mpsc::Receiver<crate::vfs::VfsResult<Vec<Entry>>> {
            use std::sync::atomic::Ordering;
            if p == self.dir
                && (self.always.load(Ordering::SeqCst) || self.hide.swap(false, Ordering::SeqCst))
            {
                let (tx, rx) = tokio::sync::mpsc::channel(1);
                tx.try_send(Err(VfsError::NotFound(p.to_path_buf())))
                    .unwrap();
                return rx;
            }
            crate::vfs::Vfs::read_dir(&crate::vfs::LocalVfs, p, n)
        }
        async fn metadata(&self, p: &Path) -> crate::vfs::VfsResult<Entry> {
            use std::sync::atomic::Ordering;
            if p == self.dir
                && self.meta.load(Ordering::SeqCst)
                && self.denied.load(Ordering::SeqCst)
            {
                return Err(ftp_error(p, "550 Permission denied", true));
            }
            crate::vfs::Vfs::metadata(&crate::vfs::LocalVfs, p).await
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> crate::vfs::VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            crate::vfs::Vfs::open_read(&crate::vfs::LocalVfs, p).await
        }
        async fn remove_dir(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            use std::sync::atomic::Ordering;
            if p == self.dir && !self.denied.swap(true, Ordering::SeqCst) {
                self.hide.store(true, Ordering::SeqCst);
                if self.sticky.load(Ordering::SeqCst) {
                    self.always.store(true, Ordering::SeqCst);
                }
                return Err(VfsError::Remote {
                    path: p.to_path_buf(),
                    message: "550 Permission denied".into(),
                });
            }
            fs::remove_dir(p).map_err(|source| VfsError::Io {
                path: p.to_path_buf(),
                source,
            })
        }
        async fn remove_file(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            use std::sync::atomic::Ordering;
            if p == self.file && !self.file_denied.swap(true, Ordering::SeqCst) {
                return Err(VfsError::Remote {
                    path: p.to_path_buf(),
                    message: "550 Permission denied".into(),
                });
            }
            fs::remove_file(p).map_err(|source| VfsError::Io {
                path: p.to_path_buf(),
                source,
            })
        }
    }

    // Issue 98: a failed remote remove followed by a listing that gives
    // `NotFound` does not prove that the directory is gone. The job
    // asks about the remove error. Skip keeps the directory and counts
    // a skip. Retry removes it. The listing gives `NotFound` one time
    // after the remove, or each time.
    #[test]
    fn failed_remote_remove_with_a_hidden_listing_asks() {
        let cases = [false, true]
            .into_iter()
            .flat_map(|always| [(always, ErrorChoice::Skip), (always, ErrorChoice::Retry)]);
        for (always, answer) in cases {
            let f = fx();
            let d = f.r.path().join("D");
            fs::create_dir(&d).unwrap();
            let wo = WalkOptions {
                subdirs: false,
                ..WalkOptions::default()
            };
            let vfs = Arc::new(Denied {
                dir: d.clone(),
                denied: Default::default(),
                ..Denied::default()
            });
            let job = job_for(
                &f,
                Location::local(f.l.path()),
                Location::new(vfs.clone(), f.r.path()),
                opts(Direction::LeftToRight, true),
                wo,
            );
            vfs.always
                .store(always, std::sync::atomic::Ordering::SeqCst);
            let mut h = H {
                error_answer: Some(answer),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            let case = format!("always {always}, {answer:?}");
            assert_eq!(h.errors.len(), 1, "{case}: {:?}", h.errors);
            assert!(
                vfs.denied.load(std::sync::atomic::Ordering::SeqCst),
                "{case}"
            );
            assert!(h.errors[0].contains("Permission denied"), "{:?}", h.errors);
            assert!(!rep.stopped);
            if answer == ErrorChoice::Skip {
                assert!(d.exists(), "{case}");
                assert_eq!((rep.done, rep.skipped), (0, 1), "{case}");
            } else {
                assert!(!d.exists(), "{case}");
                assert_eq!((rep.done, rep.skipped), (1, 0), "{case}");
            }
        }
    }

    // Issue 100: after a failed remote remove, another program replaces
    // the directory with a different empty directory. The listings give
    // `NotFound`. A Retry reads the metadata again and asks about the
    // changed directory. Skip keeps the replacement.
    #[test]
    fn retry_of_a_remote_remove_asks_about_a_replacement() {
        let f = fx();
        let d = f.r.path().join("D");
        let aside = f.r.path().join("aside");
        fs::create_dir(&d).unwrap();
        let wo = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let vfs = Arc::new(Denied {
            dir: d.clone(),
            sticky: true.into(),
            ..Denied::default()
        });
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(vfs.clone(), f.r.path()),
            opts(Direction::LeftToRight, true),
            wo,
        );
        let (dir, side) = (d.clone(), aside.clone());
        let mut h = H {
            conflict_answer: Some(ConflictChoice::Skip),
            on_error: Some(Box::new(move |_| {
                fs::rename(&dir, &side).unwrap();
                fs::create_dir(&dir).unwrap();
                let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
                fs::File::open(&dir).unwrap().set_modified(t).unwrap();
                ErrorChoice::Retry
            })),
            ..H::default()
        };
        let rep = run(&f, &job, &mut h);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert_eq!(h.conflicts, 1);
        assert!(d.exists(), "the replacement must stay");
        assert!(aside.exists());
        assert_eq!((rep.done, rep.skipped, rep.stopped), (0, 1, false));
    }

    /// A VFS on the local disk. Each `remove_dir` keeps the directory and
    /// gives the error of the FTP VFS for a 550 reply with `body`. When
    /// `gone` is set, another program removes the directory first.
    #[derive(Debug)]
    struct FtpReply {
        body: &'static str,
        gone: bool,
    }

    #[async_trait::async_trait]
    impl crate::vfs::Vfs for FtpReply {
        fn id(&self) -> &str {
            "ftp-reply"
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            p: &Path,
            n: usize,
        ) -> tokio::sync::mpsc::Receiver<crate::vfs::VfsResult<Vec<Entry>>> {
            crate::vfs::Vfs::read_dir(&crate::vfs::LocalVfs, p, n)
        }
        async fn metadata(&self, p: &Path) -> crate::vfs::VfsResult<Entry> {
            crate::vfs::Vfs::metadata(&crate::vfs::LocalVfs, p).await
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> crate::vfs::VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            crate::vfs::Vfs::open_read(&crate::vfs::LocalVfs, p).await
        }
        async fn remove_dir(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            if self.gone {
                let _ = fs::remove_dir(p);
            }
            Err(ftp_error(p, self.body, false))
        }
    }

    /// The error of the FTP VFS for a 550 reply with `body`.
    fn ftp_error(p: &Path, body: &str, always_missing: bool) -> VfsError {
        let r = suppaftp::types::Response::new(
            suppaftp::Status::FileUnavailable,
            body.as_bytes().to_vec(),
        );
        crate::remote::ftp::map_error(p, suppaftp::FtpError::UnexpectedResponse(r), always_missing)
    }

    // Issue 101: an FTP reply that gives the name `not found` of a denied
    // directory gives the error question. Skip counts one skip.
    #[test]
    fn denied_ftp_remove_of_a_directory_named_not_found_asks() {
        let f = fx();
        let d = f.r.path().join("not found");
        fs::create_dir(&d).unwrap();
        let wo = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let body = format!("550 {}: Permission denied", d.display());
        let vfs = Arc::new(FtpReply {
            body: Box::leak(body.into_boxed_str()),
            gone: false,
        });
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(vfs, f.r.path()),
            opts(Direction::LeftToRight, true),
            wo,
        );
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert!(h.errors[0].contains("Permission denied"), "{:?}", h.errors);
        assert!(d.exists());
        assert_eq!((rep.done, rep.skipped, rep.stopped), (0, 1, false));
    }

    // Issue 99: vsftpd gives the same 550 reply for a missing directory
    // and for a denied directory. The job cannot know that the directory
    // is gone, thus it asks. Skip counts a skip. Retry reads the
    // metadata again, finds no directory and asks nothing more.
    #[test]
    fn ambiguous_vsftpd_reply_for_a_gone_directory_asks_one_time() {
        for answer in [ErrorChoice::Skip, ErrorChoice::Retry] {
            let f = fx();
            let d = f.r.path().join("D");
            fs::create_dir(&d).unwrap();
            let wo = WalkOptions {
                subdirs: false,
                ..WalkOptions::default()
            };
            let vfs = Arc::new(FtpReply {
                body: "550 Remove directory operation failed.",
                gone: true,
            });
            let job = job_for(
                &f,
                Location::local(f.l.path()),
                Location::new(vfs, f.r.path()),
                opts(Direction::LeftToRight, true),
                wo,
            );
            let mut h = H {
                error_answer: Some(answer),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            assert_eq!(h.errors.len(), 1, "{answer:?}: {:?}", h.errors);
            assert!(h.errors[0].contains("Remove directory operation failed"));
            assert!(!d.exists());
            let want = if answer == ErrorChoice::Skip { 1 } else { 0 };
            assert_eq!(
                (rep.done, rep.skipped, rep.stopped),
                (0, want, false),
                "{answer:?}"
            );
        }
    }

    // Review of PR 103, item 3: a server that gives only the name of a
    // denied directory named `not found`. The job asks. Skip counts a
    // skip.
    #[test]
    fn denied_ftp_remove_with_only_the_name_asks() {
        let f = fx();
        let d = f.r.path().join("not found");
        fs::create_dir(&d).unwrap();
        let wo = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let vfs = Arc::new(FtpReply {
            body: "550 not found: Operation forbidden",
            gone: false,
        });
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(vfs, f.r.path()),
            opts(Direction::LeftToRight, true),
            wo,
        );
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert!(d.exists());
        assert_eq!((rep.done, rep.skipped, rep.stopped), (0, 1, false));
    }

    // Review of PR 103, item 2: after a denied remove, the MLST reply
    // `550 Permission denied` is not proof that the directory is gone.
    // Retry gives a second question. Skip counts a skip.
    #[test]
    fn denied_metadata_after_a_retry_asks_again() {
        let f = fx();
        let d = f.r.path().join("D");
        fs::create_dir(&d).unwrap();
        let wo = WalkOptions {
            subdirs: false,
            ..WalkOptions::default()
        };
        let vfs = Arc::new(Denied {
            dir: d.clone(),
            sticky: true.into(),
            meta: true.into(),
            ..Denied::default()
        });
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(vfs, f.r.path()),
            opts(Direction::LeftToRight, true),
            wo,
        );
        let mut n = 0;
        let mut h = H {
            on_error: Some(Box::new(move |_| {
                n += 1;
                if n == 1 {
                    ErrorChoice::Retry
                } else {
                    ErrorChoice::Skip
                }
            })),
            ..H::default()
        };
        let rep = run(&f, &job, &mut h);
        assert_eq!(h.errors.len(), 2, "{:?}", h.errors);
        assert!(h.errors[1].contains("Permission denied"), "{:?}", h.errors);
        assert!(d.exists());
        assert_eq!((rep.done, rep.skipped, rep.stopped), (0, 1, false));
    }

    // Issue 102: a tree delete. Another program replaces an empty child
    // during the error question of its remove. Retry asks about the
    // changed child. Skip keeps the child and its parent. A tree delete
    // without a change still removes all.
    #[test]
    fn tree_delete_asks_about_a_replaced_child() {
        for replace in [true, false] {
            let f = fx();
            let parent = f.r.path().join("P");
            let child = parent.join("C");
            let aside = f.r.path().join("aside");
            fs::create_dir_all(&child).unwrap();
            fs::write(parent.join("file"), "x").unwrap();
            let vfs = Arc::new(Denied {
                dir: child.clone(),
                sticky: true.into(),
                ..Denied::default()
            });
            let job = job_for(
                &f,
                Location::local(f.l.path()),
                Location::new(vfs, f.r.path()),
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            let (c, side) = (child.clone(), aside.clone());
            let mut n = 0;
            let mut h = H {
                conflict_answer: Some(ConflictChoice::Skip),
                on_error: Some(Box::new(move |_| {
                    n += 1;
                    if n > 1 {
                        return ErrorChoice::Skip;
                    }
                    if replace {
                        fs::rename(&c, &side).unwrap();
                        fs::create_dir(&c).unwrap();
                        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_234_567);
                        fs::File::open(&c).unwrap().set_modified(t).unwrap();
                    }
                    ErrorChoice::Retry
                })),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            assert_eq!(h.errors.len(), 1, "{replace}: {:?}", h.errors);
            assert!(!parent.join("file").exists(), "{replace}");
            if replace {
                assert_eq!(h.conflicts, 1);
                assert!(child.exists(), "the replacement must stay");
                assert!(aside.exists());
                assert_eq!((rep.done, rep.skipped, rep.stopped), (1, 1, false));
            } else {
                assert_eq!(h.conflicts, 0);
                assert!(!parent.exists());
                assert_eq!((rep.done, rep.skipped, rep.stopped), (3, 0, false));
            }
        }
    }

    // Issue 102, Opus review: the job removes `P/a`. During the error
    // question of `P/b`, another program replaces `P` with an empty
    // directory. The job must not take the replacement as the approved
    // state of `P`. It asks, and Skip keeps the replacement. With
    // `keep_b`, the other program also moves `b` into the new `P`. Then
    // the Retry finds the approved `b` and removes it, but the new `P` is
    // not the approved `P`. It gets the question.
    #[test]
    fn tree_delete_asks_about_a_parent_replaced_during_a_question() {
        for keep_b in [false, true] {
            let f = fx();
            let parent = f.r.path().join("P");
            let aside = f.r.path().join("aside");
            fs::create_dir(&parent).unwrap();
            fs::write(parent.join("a"), "a").unwrap();
            fs::write(parent.join("b"), "b").unwrap();
            let vfs = Arc::new(Denied {
                file: parent.join("b"),
                ..Denied::default()
            });
            let job = job_for(
                &f,
                Location::local(f.l.path()),
                Location::new(vfs, f.r.path()),
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            let (p, side) = (parent.clone(), aside.clone());
            let mut n = 0;
            let mut h = H {
                conflict_answer: Some(ConflictChoice::Skip),
                on_error: Some(Box::new(move |_| {
                    n += 1;
                    if n > 1 {
                        return ErrorChoice::Skip;
                    }
                    fs::rename(&p, &side).unwrap();
                    fs::create_dir(&p).unwrap();
                    if keep_b {
                        fs::rename(side.join("b"), p.join("b")).unwrap();
                    }
                    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_234_567);
                    fs::File::open(&p).unwrap().set_modified(t).unwrap();
                    ErrorChoice::Retry
                })),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            assert_eq!(h.errors.len(), 1, "{keep_b}: {:?}", h.errors);
            assert_eq!(h.conflicts, 1, "{keep_b}");
            assert!(parent.exists(), "{keep_b}: the replacement must stay");
            if keep_b {
                assert!(!parent.join("b").exists());
                assert_eq!((rep.done, rep.skipped, rep.stopped), (2, 1, false));
            } else {
                assert_eq!(read(&aside, "b").as_deref(), Some("b"));
                assert_eq!((rep.done, rep.skipped, rep.stopped), (1, 1, false));
            }
        }
    }

    /// A VFS on the local disk that counts the reads of metadata.
    #[derive(Debug, Default)]
    struct MetaCount {
        reads: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl crate::vfs::Vfs for MetaCount {
        fn id(&self) -> &str {
            "counting"
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            p: &Path,
            n: usize,
        ) -> tokio::sync::mpsc::Receiver<crate::vfs::VfsResult<Vec<Entry>>> {
            crate::vfs::Vfs::read_dir(&crate::vfs::LocalVfs, p, n)
        }
        async fn metadata(&self, p: &Path) -> crate::vfs::VfsResult<Entry> {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            crate::vfs::Vfs::metadata(&crate::vfs::LocalVfs, p).await
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> crate::vfs::VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            crate::vfs::Vfs::open_read(&crate::vfs::LocalVfs, p).await
        }
        async fn remove_file(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            fs::remove_file(p).map_err(|source| VfsError::Io {
                path: p.to_path_buf(),
                source,
            })
        }
        async fn remove_dir(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            fs::remove_dir(p).map_err(|source| VfsError::Io {
                path: p.to_path_buf(),
                source,
            })
        }
    }

    // Issue 102, Opus review: the checks of the parents must not make a
    // remote tree delete slow. Each read of metadata is a round trip to
    // the server. A tree delete without errors reads the metadata of each
    // file one time, and of each directory a small number of times.
    #[test]
    fn remote_tree_delete_reads_few_metadata() {
        let f = fx();
        for i in 0..50 {
            put(f.r.path(), &format!("P/{i:02}"), "x");
            put(f.r.path(), &format!("P/S/{i:02}"), "x");
        }
        let vfs = Arc::new(MetaCount::default());
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(vfs.clone(), f.r.path()),
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        vfs.reads.store(0, std::sync::atomic::Ordering::SeqCst);
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(h.errors.is_empty(), "{:?}", h.errors);
        assert_eq!((rep.done, rep.skipped), (102, 0));
        assert!(!f.r.path().join("P").exists());
        let reads = vfs.reads.load(std::sync::atomic::Ordering::SeqCst);
        assert!(reads <= 100 + 15, "{reads} reads of metadata");
    }

    // Issue 102, Opus review: the job removes `P/a`. `P/b` changed after
    // the preview, thus it gets the changed-entry question. During the
    // question, another program replaces `P` and moves `b` into it. The
    // answer Delete removes `b`. The new `P` gets a question, and Skip
    // keeps it.
    #[test]
    fn tree_delete_asks_about_a_parent_replaced_during_a_changed_question() {
        let f = fx();
        let parent = f.r.path().join("P");
        let aside = f.r.path().join("aside");
        put(f.r.path(), "P/a", "a");
        put(f.r.path(), "P/b", "b");
        let job = job_for(
            &f,
            Location::local(f.l.path()),
            Location::new(Arc::new(MetaCount::default()), f.r.path()),
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        fs::write(parent.join("b"), "b is longer now").unwrap();
        let (p, side) = (parent.clone(), aside.clone());
        let mut asked = 0;
        let mut h = H {
            on_changed: Some(Box::new(move |_| {
                asked += 1;
                if asked == 1 {
                    fs::rename(&p, &side).unwrap();
                    fs::create_dir(&p).unwrap();
                    fs::rename(side.join("b"), p.join("b")).unwrap();
                    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_234_567);
                    fs::File::open(&p).unwrap().set_modified(t).unwrap();
                }
            })),
            ..H::default()
        };
        // Delete for `b`, then Skip for `P`.
        h.conflict_answers = Some(vec![ConflictChoice::Skip, ConflictChoice::Overwrite]);
        let rep = run(&f, &job, &mut h);
        assert!(h.errors.is_empty(), "{:?}", h.errors);
        assert_eq!(h.conflicts, 2);
        assert!(parent.exists(), "the replacement must stay");
        assert!(!parent.join("b").exists());
        assert_eq!((rep.done, rep.skipped, rep.stopped), (2, 1, false));
    }

    // Review 3 of PR 103: a server gives a relative path of a denied
    // directory named `not found`, also with a space in the path. The job
    // asks. Skip counts a skip.
    #[test]
    fn denied_ftp_remove_with_a_relative_path_asks() {
        for body in [
            "550 sub/not found: Operation failed",
            "550 my dir/not found: Operation failed",
        ] {
            let f = fx();
            let dir = if body.contains("my dir") {
                "my dir"
            } else {
                "sub"
            };
            let d = f.r.path().join(dir).join("not found");
            fs::create_dir_all(&d).unwrap();
            let vfs = Arc::new(FtpReply { body, gone: false });
            let job = job_for(
                &f,
                Location::local(f.l.path()),
                Location::new(vfs, f.r.path()),
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            let mut h = H::default();
            let rep = run(&f, &job, &mut h);
            // The remove of `not found` fails. Its parent is then not empty.
            assert_eq!(h.errors.len(), 1, "{body}: {:?}", h.errors);
            assert!(d.exists(), "{body}");
            assert_eq!(
                (rep.done, rep.skipped, rep.stopped),
                (0, 1, false),
                "{body}"
            );
        }
    }

    // Issue 80: a read error of a deleted directory without preview
    // entries gives the error question. Retry, Skip and Stop.
    #[test]
    fn flat_directory_delete_shows_a_read_error() {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |p: &Path, m: u32| fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
        for answer in [ErrorChoice::Retry, ErrorChoice::Skip, ErrorChoice::Stop] {
            let f = fx();
            let d = f.r.path().join("D");
            fs::create_dir(&d).unwrap();
            let wo = WalkOptions {
                subdirs: false,
                ..WalkOptions::default()
            };
            let job = job_for(
                &f,
                Location::local(f.l.path()),
                Location::local(f.r.path()),
                opts(Direction::LeftToRight, true),
                wo,
            );
            mode(&d, 0o000);
            if fs::read_dir(&d).is_ok() {
                mode(&d, 0o755);
                eprintln!("the permissions have no effect: no test");
                return;
            }
            let dir = d.clone();
            let mut h = H {
                on_error: Some(Box::new(move |_| {
                    // The retry gives the read permission again.
                    if answer == ErrorChoice::Retry {
                        mode(&dir, 0o755);
                    }
                    answer
                })),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            let stays = d.exists();
            if stays {
                mode(&d, 0o755);
            }
            assert_eq!(h.errors.len(), 1, "{answer:?}: {:?}", h.errors);
            assert!(h.errors[0].contains("D"), "{:?}", h.errors);
            match answer {
                ErrorChoice::Retry => {
                    assert!(!stays);
                    assert_eq!((rep.done, rep.skipped, rep.stopped), (1, 0, false));
                }
                ErrorChoice::Skip => {
                    assert!(stays);
                    assert_eq!((rep.done, rep.skipped, rep.stopped), (0, 1, false));
                }
                _ => {
                    assert!(stays);
                    assert!(rep.stopped);
                }
            }
        }
    }

    // Issue 40: a delete of a directory and a delete of its child on the
    // same side. A changed child gets one question. A skip keeps it.
    #[test]
    fn parent_and_child_deletes_ask_one_time() {
        for answer in [ConflictChoice::Skip, ConflictChoice::Overwrite] {
            let f = fx();
            fs::create_dir(f.l.path().join("D")).unwrap();
            put(f.r.path(), "D/item", "x");
            let mut job = local_job(
                &f,
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            for r in &mut job.rows {
                if r.path == Path::new("D") {
                    r.action = SyncAction::DeleteRight;
                }
            }
            // The preview entries of the deleted directory.
            let tree =
                f.rt.block_on(walk(
                    Arc::new(crate::vfs::LocalVfs),
                    &f.r.path().join("D"),
                    &WalkOptions::default(),
                    &Control::new(),
                ))
                .unwrap();
            job.contents.insert(PathBuf::from("D"), tree.entries);
            let deletes = job
                .rows
                .iter()
                .filter(|r| r.action == SyncAction::DeleteRight)
                .count();
            assert_eq!(deletes, 2);
            put(f.r.path(), "D/item", "edited after the preview");
            let mut h = H {
                conflict_answer: Some(answer),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            assert!(!rep.stopped, "{:?}", h.errors);
            assert_eq!(h.conflicts, 1, "{answer:?}");
            let skip = answer == ConflictChoice::Skip;
            assert_eq!(rep.skipped, usize::from(skip), "{answer:?}");
            assert_eq!(f.r.path().join("D/item").exists(), skip, "{answer:?}");
            assert_eq!(f.r.path().join("D").exists(), skip, "{answer:?}");
        }
    }

    // Issue 17: a directory of the preview that is now a file. The job
    // does not delete the file without a new approval.
    #[test]
    fn directory_that_became_a_file_after_the_preview_stays() {
        let f = fx();
        put(f.r.path(), "extra/sub/x", "x");
        put(f.r.path(), "extra/y", "y");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        fs::remove_dir_all(f.r.path().join("extra/sub")).unwrap();
        put(f.r.path(), "extra/sub", "a file now");
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped, "{:?}", h.errors);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert_eq!(read(f.r.path(), "extra/sub").as_deref(), Some("a file now"));
        assert!(!f.r.path().join("extra/y").exists());
    }

    // Issue 37: a question about one entry can make the check of an
    // earlier entry old. The job does not delete a directory that
    // another program put at the place of a checked file, and it keeps
    // an edit.
    #[test]
    fn question_cannot_make_an_earlier_check_old() {
        use std::cell::Cell;
        use std::rc::Rc;
        for replace in [true, false] {
            let f = fx();
            put(f.r.path(), "extra/a", "a");
            put(f.r.path(), "extra/b", "b");
            let job = local_job(
                &f,
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            put(f.r.path(), "extra/b", "b is longer now");
            let a = f.r.path().join("extra/a");
            let acted = Rc::new(Cell::new(false));
            let acted2 = Rc::clone(&acted);
            let mut h = H {
                conflict_answer: Some(ConflictChoice::Skip),
                on_changed: Some(Box::new(move |_| {
                    if a.is_file() {
                        acted2.set(true);
                        fs::remove_file(&a).unwrap();
                        if replace {
                            put(&a, "new", "new");
                        } else {
                            fs::write(&a, b"a was edited").unwrap();
                        }
                    }
                })),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            let r = f.r.path();
            assert!(!rep.stopped, "{replace}: {:?}", h.errors);
            assert_eq!(read(r, "extra/b").as_deref(), Some("b is longer now"));
            match (acted.get(), replace) {
                (false, _) => assert!(!r.join("extra/a").exists()),
                (true, true) => assert_eq!(read(r, "extra/a/new").as_deref(), Some("new")),
                (true, false) => {
                    assert_eq!(read(r, "extra/a").as_deref(), Some("a was edited"));
                }
            }
        }
    }

    // Issue 37: the entry of the question changes during the question.
    // The answer Delete does not remove the new entry.
    #[test]
    fn change_during_the_question_needs_a_new_answer() {
        for replace in [true, false] {
            let f = fx();
            put(f.r.path(), "extra/b", "b");
            let job = local_job(
                &f,
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            put(f.r.path(), "extra/b", "b is longer now");
            let b = f.r.path().join("extra/b");
            let mut done = false;
            let mut h = H {
                conflict_answer: Some(ConflictChoice::Overwrite),
                error_answer: Some(ErrorChoice::Skip),
                on_changed: Some(Box::new(move |_| {
                    if !done {
                        done = true;
                        fs::remove_file(&b).unwrap();
                        if replace {
                            put(&b, "new", "new");
                        } else {
                            fs::write(&b, b"edited in the question").unwrap();
                        }
                    }
                })),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            let r = f.r.path();
            assert!(!rep.stopped, "{replace}: {:?}", h.errors);
            if replace {
                assert_eq!(read(r, "extra/b/new").as_deref(), Some("new"));
            } else {
                // The second question shows the new state. The answer
                // Delete then applies to it. The change in the question
                // also changed `extra`, thus its remove gets the third
                // question (issue 102).
                assert_eq!(h.conflicts, 3, "{:?}", h.errors);
                assert!(!b_exists(r));
            }
        }
    }

    fn b_exists(r: &Path) -> bool {
        r.join("extra/b").exists()
    }

    // Issues 36 and 43: a local root that is gone, a link to nothing or
    // a regular file. The job stops before a delete. Both sides.
    #[test]
    fn missing_local_root_stops_the_job() {
        for case in ["left", "right", "dangling", "left file", "right file"] {
            let f = fx();
            let base = f.l.path().to_path_buf();
            let (l, r) = (base.join("l"), base.join("r"));
            fs::create_dir(&l).unwrap();
            put(&r, "extra/a", "a");
            put(&r, "extra/b", "b");
            let target = base.join("target");
            let (left, right) = if case == "dangling" {
                fs::create_dir(&target).unwrap();
                symlink(&target, base.join("link")).unwrap();
                (base.join("link"), r.clone())
            } else {
                (l.clone(), r.clone())
            };
            let job = job_for(
                &f,
                Location::local(&left),
                Location::local(&right),
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            match case {
                "left" => fs::remove_dir(&l).unwrap(),
                "right" => fs::rename(&r, base.join("moved")).unwrap(),
                // Issue 43: a regular file at the place of a root.
                "left file" => {
                    fs::remove_dir(&l).unwrap();
                    fs::write(&l, b"not a directory").unwrap();
                }
                "right file" => {
                    fs::rename(&r, base.join("moved")).unwrap();
                    fs::write(&r, b"not a directory").unwrap();
                }
                _ => fs::remove_dir(&target).unwrap(),
            }
            let before = snapshot(&base);
            let mut h = H::default();
            let rep = run(&f, &job, &mut h);
            assert!(rep.stopped, "{case}");
            assert_eq!(h.errors.len(), 1, "{case}: {:?}", h.errors);
            assert_eq!(snapshot(&base), before, "{case}");
        }
    }

    // Issue 34: a file of the preview that is now an empty directory.
    // The job gives an error and keeps the directory.
    #[test]
    fn file_that_became_an_empty_directory_stays() {
        let f = fx();
        put(f.r.path(), "extra/a", "a");
        put(f.r.path(), "extra/b", "b");
        let job = local_job(
            &f,
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        fs::remove_file(f.r.path().join("extra/a")).unwrap();
        fs::create_dir(f.r.path().join("extra/a")).unwrap();
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped, "{:?}", h.errors);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert!(f.r.path().join("extra/a").is_dir());
        assert!(!f.r.path().join("extra/b").exists());
    }

    /// A row of a plan for the test of the check before the copies.
    fn plan_row(path: &str, kind: EntryKind, action: SyncAction) -> SyncRow {
        let e = Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new(path)),
            kind,
            1,
            1,
            0,
            0o644,
        );
        let copy = action == SyncAction::CopyRight;
        SyncRow {
            path: PathBuf::from(path),
            left: copy.then(|| e.clone()),
            right: (!copy || kind == EntryKind::Dir).then_some(e),
            state: crate::sync::SyncState::LeftOnly,
            action,
        }
    }

    // Issue 38: a large flat mirror. The check before the copies does
    // not compare each copy with each delete, and it obeys a stop.
    #[test]
    fn check_of_a_large_plan_is_fast_and_obeys_a_stop() {
        let f = fx();
        let mut rows = Vec::new();
        for i in 0..50_000 {
            rows.push(plan_row(
                &format!("n{i:05}"),
                EntryKind::File,
                SyncAction::CopyRight,
            ));
            rows.push(plan_row(
                &format!("o{i:05}"),
                EntryKind::File,
                SyncAction::DeleteRight,
            ));
        }
        let job = SyncJob {
            left: Location::local(f.l.path()),
            right: Location::local(f.r.path()),
            rows,
            verify: false,
            walk: WalkOptions::default(),
            contents: BTreeMap::new(),
        };
        let ctl = Control::new();
        ctl.stop();
        let start = std::time::Instant::now();
        let rep = run_sync(f.rt.handle(), &job, &ctl, &mut H::default());
        let took = start.elapsed();
        assert!(rep.stopped);
        assert_eq!(rep.done, 0);
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");

        // The same plan with a delete of a directory and a copy into it
        // at the end. The check runs through all copies with the index.
        let mut job = job;
        job.rows
            .push(plan_row("zz", EntryKind::Dir, SyncAction::DeleteRight));
        job.rows
            .push(plan_row("zz/x", EntryKind::File, SyncAction::CopyRight));
        let mut h = H::default();
        let start = std::time::Instant::now();
        let rep = run(&f, &job, &mut h);
        let took = start.elapsed();
        assert!(rep.stopped);
        assert_eq!(rep.done, 0);
        assert!(
            h.errors[0].contains("after the copy into it"),
            "{:?}",
            h.errors
        );
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
    }

    // Issue 38: the index of the check finds a conflict below several
    // directory levels, and only on the same side.
    #[test]
    fn check_finds_a_deep_conflict() {
        let f = fx();
        let rows = vec![
            plan_row("a", EntryKind::Dir, SyncAction::DeleteRight),
            plan_row("a/b/c/d", EntryKind::File, SyncAction::CopyRight),
        ];
        let job = SyncJob {
            left: Location::local(f.l.path()),
            right: Location::local(f.r.path()),
            rows,
            verify: false,
            walk: WalkOptions::default(),
            contents: BTreeMap::new(),
        };
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(rep.stopped);
        assert!(
            h.errors[0].contains("after the copy into it"),
            "{:?}",
            h.errors
        );
    }

    // Issue 42: a retry after a delete error checks the entry again.
    // A change during the error question gets the question about a
    // changed entry. Without a change, the retry deletes the entry.
    #[test]
    fn retry_of_a_delete_checks_the_entry_again() {
        use std::os::unix::fs::PermissionsExt;
        if rustix::process::geteuid().is_root() {
            return;
        }
        for (edit, answer) in [
            (true, ConflictChoice::Skip),
            (true, ConflictChoice::Stop),
            (true, ConflictChoice::Overwrite),
            (false, ConflictChoice::Skip),
        ] {
            let f = fx();
            put(f.r.path(), "extra/a", "a");
            let job = local_job(
                &f,
                opts(Direction::LeftToRight, true),
                WalkOptions::default(),
            );
            let extra = f.r.path().join("extra");
            fs::set_permissions(&extra, fs::Permissions::from_mode(0o500)).unwrap();
            let extra2 = extra.clone();
            let mut tries = 0;
            let mut h = H {
                conflict_answer: Some(answer),
                on_error: Some(Box::new(move |_| {
                    tries += 1;
                    if tries > 1 {
                        return ErrorChoice::Skip;
                    }
                    fs::set_permissions(&extra2, fs::Permissions::from_mode(0o700)).unwrap();
                    if edit {
                        fs::write(extra2.join("a"), b"edited in the error question").unwrap();
                    }
                    ErrorChoice::Retry
                })),
                ..H::default()
            };
            let rep = run(&f, &job, &mut h);
            // The job removes `extra` when it deletes `a`.
            let _ = fs::set_permissions(&extra, fs::Permissions::from_mode(0o700));
            let case = format!("edit: {edit}, {answer:?}");
            assert_eq!(h.conflicts, usize::from(edit), "{case}: {:?}", h.errors);
            assert_eq!(
                rep.stopped,
                answer == ConflictChoice::Stop && edit,
                "{case}"
            );
            let skip = edit && answer == ConflictChoice::Skip;
            assert_eq!(rep.skipped, usize::from(skip), "{case}");
            let kept = edit && answer != ConflictChoice::Overwrite;
            assert_eq!(extra.join("a").exists(), kept, "{case}");
            if kept {
                assert_eq!(
                    read(f.r.path(), "extra/a").as_deref(),
                    Some("edited in the error question")
                );
            }
        }
    }

    /// A remote VFS for the checks of the roots. The root has the type
    /// `root`, or it is gone. Each other path is a file. The VFS records
    /// each remove.
    #[derive(Debug)]
    struct FakeRemote {
        root: Option<EntryKind>,
        removed: std::sync::Mutex<Vec<PathBuf>>,
    }

    #[async_trait::async_trait]
    impl crate::vfs::Vfs for FakeRemote {
        fn id(&self) -> &str {
            "fake-remote"
        }
        fn url(&self) -> Option<String> {
            Some("sftp://u@h".into())
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            _: &Path,
            _: usize,
        ) -> tokio::sync::mpsc::Receiver<crate::vfs::VfsResult<Vec<Entry>>> {
            tokio::sync::mpsc::channel(1).1
        }
        async fn metadata(&self, p: &Path) -> crate::vfs::VfsResult<Entry> {
            let kind = if p == Path::new("/srv") {
                self.root
                    .ok_or_else(|| VfsError::NotFound(p.to_path_buf()))?
            } else {
                EntryKind::File
            };
            let name = p.file_name().unwrap_or_default();
            Ok(Entry::new(
                Box::<std::ffi::OsStr>::from(name),
                kind,
                1,
                1,
                0,
                0o644,
            ))
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> crate::vfs::VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
        async fn remove_file(&self, p: &Path) -> crate::vfs::VfsResult<()> {
            self.removed.lock().unwrap().push(p.to_path_buf());
            Ok(())
        }
    }

    // Issue 44: the job refuses a root in a search tab or in the stash.
    // It does not trust the check of the user interface.
    #[test]
    fn search_and_stash_roots_are_refused() {
        use crate::vfs::SearchVfs;
        for stash in [false, true] {
            let f = fx();
            put(f.r.path(), "extra", "x");
            let search = if stash {
                SearchVfs::new_stash(f.r.path())
            } else {
                SearchVfs::new(f.r.path(), "*", "")
            };
            let right = Location::new(Arc::new(search), f.r.path());
            // The entry of the plan is the entry on the disk. Thus only
            // the check of the root can stop the delete.
            let entry =
                f.rt.block_on(crate::vfs::Vfs::metadata(
                    &crate::vfs::LocalVfs,
                    &f.r.path().join("extra"),
                ))
                .unwrap();
            let mut row = plan_row("extra", EntryKind::File, SyncAction::DeleteRight);
            row.right = Some(entry);
            let job = SyncJob {
                left: Location::local(f.l.path()),
                right,
                rows: vec![row],
                verify: false,
                walk: WalkOptions::default(),
                contents: BTreeMap::new(),
            };
            let mut h = H::default();
            let rep = run(&f, &job, &mut h);
            assert!(rep.stopped, "stash: {stash}");
            assert_eq!(h.errors.len(), 1, "stash: {stash}: {:?}", h.errors);
            assert_eq!(
                read(f.r.path(), "extra").as_deref(),
                Some("x"),
                "stash: {stash}"
            );
        }
    }

    // Issue 44: a remote root that is gone or that is a file. The job
    // stops before the first change.
    #[test]
    fn remote_root_that_is_not_a_directory_stops_the_job() {
        for root in [None, Some(EntryKind::File)] {
            let f = fx();
            let vfs = Arc::new(FakeRemote {
                root,
                removed: std::sync::Mutex::default(),
            });
            let job = SyncJob {
                left: Location::local(f.l.path()),
                right: Location::new(vfs.clone(), "/srv"),
                rows: vec![plan_row("extra", EntryKind::File, SyncAction::DeleteRight)],
                verify: false,
                walk: WalkOptions::default(),
                contents: BTreeMap::new(),
            };
            let mut h = H::default();
            let rep = run(&f, &job, &mut h);
            assert!(rep.stopped, "{root:?}");
            assert_eq!(h.errors.len(), 1, "{root:?}: {:?}", h.errors);
            assert!(vfs.removed.lock().unwrap().is_empty(), "{root:?}");
        }
        // A remote root that is a directory works.
        let f = fx();
        let vfs = Arc::new(FakeRemote {
            root: Some(EntryKind::Dir),
            removed: std::sync::Mutex::default(),
        });
        let job = SyncJob {
            left: Location::local(f.l.path()),
            right: Location::new(vfs.clone(), "/srv"),
            rows: vec![plan_row("extra", EntryKind::File, SyncAction::DeleteRight)],
            verify: false,
            walk: WalkOptions::default(),
            contents: BTreeMap::new(),
        };
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped, "{:?}", h.errors);
        assert_eq!(
            *vfs.removed.lock().unwrap(),
            vec![PathBuf::from("/srv/extra")]
        );
    }

    // Issue 41: a bind mount shows one directory at two paths. The
    // mount table gives the path in the file system of each root.
    #[test]
    fn mount_table_gives_the_path_in_the_file_system() {
        let table = "\
22 1 8:1 / / rw - ext4 /dev/sda1 rw
30 22 0:47 / /tmp rw - tmpfs tmpfs rw
905 30 0:47 /t/a /tmp/b\\040m rw - tmpfs tmpfs rw
906 22 8:1 /home/u /srv rw - ext4 /dev/sda1 rw
";
        let key = |p: &str| fs_key(table.as_bytes(), Path::new(p), None);
        assert_eq!(key("/tmp/t"), Some(("0:47".into(), PathBuf::from("/t"))));
        assert_eq!(
            key("/tmp/b m/x"),
            Some(("0:47".into(), PathBuf::from("/t/a/x")))
        );
        assert_eq!(key("/srv"), Some(("8:1".into(), PathBuf::from("/home/u"))));
        assert_eq!(key("/srvx"), Some(("8:1".into(), PathBuf::from("/srvx"))));
        assert_eq!(fs_key(b"", Path::new("/x"), None), None);
    }

    // Issue 72: a later mount at a parent hides an earlier mount below
    // it. The mount table still lists the hidden mount.
    #[test]
    fn mount_table_ignores_a_hidden_mount() {
        let table = "\
22 1 8:1 / / rw - ext4 /dev/sda1 rw
40 22 0:50 / /x/y rw - tmpfs a rw
41 22 0:51 /b /x rw - tmpfs b rw
";
        // Without the mount ID, the table does not tell which of the two
        // mounts is visible.
        let key = |p: &str, id| fs_key(table.as_bytes(), Path::new(p), id);
        assert_eq!(key("/x/y/z", None), None);
        assert_eq!(
            key("/x/y", Some(41)),
            Some(("0:51".into(), PathBuf::from("/b/y")))
        );
        assert_eq!(
            key("/x/y/z", Some(41)),
            Some(("0:51".into(), PathBuf::from("/b/y/z")))
        );
        assert_eq!(key("/a", None), Some(("8:1".into(), PathBuf::from("/a"))));
        // Issue 89: an ID that the table does not list tells that the
        // table is old. One candidate is then not a proof.
        assert_eq!(key("/a", Some(999)), None);
        assert_eq!(key("/x/y/z", Some(999)), None);
        // Issue 88: the hidden mount has the later line.
        let moved = "\
22 1 8:1 / / rw - ext4 /dev/sda1 rw
41 22 0:51 /b /x rw - tmpfs b rw
42 22 0:50 / /x/y rw - tmpfs a rw
";
        let key = |p: &str, id| fs_key(moved.as_bytes(), Path::new(p), id);
        assert_eq!(key("/x/y/z", None), None);
        assert_eq!(
            key("/x/y/z", Some(41)),
            Some(("0:51".into(), PathBuf::from("/b/y/z")))
        );
        // A mount on top of the hiding mount.
        let table = format!("{table}43 41 0:52 / /x/y rw - tmpfs c rw\n");
        let key = |p: &str| fs_key(table.as_bytes(), Path::new(p), None);
        assert_eq!(key("/x/y/z"), None);
        let key = |p: &str| fs_key(table.as_bytes(), Path::new(p), Some(43));
        assert_eq!(key("/x/y/z"), Some(("0:52".into(), PathBuf::from("/z"))));
        // A moved mount keeps its line before the line of its new parent.
        let table = "\
22 1 8:1 / / rw - ext4 /dev/sda1 rw
40 41 0:50 / /p/a rw - tmpfs a rw
41 22 0:51 / /p rw - tmpfs b rw
";
        let key = |p: &str| fs_key(table.as_bytes(), Path::new(p), None);
        assert_eq!(key("/p/a/f"), Some(("0:50".into(), PathBuf::from("/f"))));
        assert_eq!(key("/p/b"), Some(("0:51".into(), PathBuf::from("/b"))));
    }

    // Issue 77: the mount table keeps the bytes of each path. A name that
    // is not UTF-8 does not disable the check.
    #[test]
    fn mount_table_with_bytes_that_are_not_utf8() {
        use std::os::unix::ffi::OsStrExt;
        let table = b"\
1 0 8:1 / / rw - ext4 /dev/sda1 rw
30 1 0:47 / /tmp rw - tmpfs tmpfs rw
31 30 0:9 / /tmp/odd\xff rw - tmpfs tmpfs rw
905 30 0:47 /t/\xfe /tmp/b rw - tmpfs tmpfs rw
";
        let raw = |b: &[u8]| PathBuf::from(std::ffi::OsStr::from_bytes(b));
        assert_eq!(
            fs_key(table, Path::new("/tmp/b/x"), None),
            Some(("0:47".into(), raw(b"/t/\xfe/x")))
        );
        assert_eq!(
            fs_key(table, &raw(b"/tmp/odd\xff/y"), None),
            Some(("0:9".into(), PathBuf::from("/y")))
        );
        // Without the mount table, the check cannot prove that two roots
        // are separate.
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("a")).unwrap();
        fs::create_dir(d.path().join("b")).unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        assert_eq!(same_tree_in(None, &a, &b, [None, None]), None);
        assert_eq!(same_tree_in(Some(table), &a, &b, [None, None]), Some(false));
        assert_eq!(same_tree_in(None, d.path(), &a, [None, None]), Some(true));
    }

    /// The environment variable that gives the paths of the bind mount
    /// test to the child process.
    const BIND_ENV: &str = "TUIFILE_SYNC_BIND_TEST";

    /// The environment variable that makes `mount_id` give `None`.
    pub(super) const NO_MNT_ID_ENV: &str = "TUIFILE_SYNC_NO_MNT_ID";

    // Issue 41: a source alias of a target descendant through a bind
    // mount, and a target alias of a source ancestor. A bind mount
    // needs a mount namespace. The test starts itself in `unshare -rm`.
    // Without `unshare`, the test does nothing.
    #[test]
    fn bind_mount_alias_of_a_root_is_refused() {
        if std::env::var_os(BIND_ENV).is_some() {
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new("unshare")
            .args(["-rm", "true"])
            .output();
        if !out.is_ok_and(|o| o.status.success()) {
            eprintln!("unshare -rm is not available: no test");
            return;
        }
        // Issue 90: the second run is a kernel without `STATX_MNT_ID`.
        for no_id in [false, true] {
            let base = tempfile::tempdir().unwrap();
            let mut cmd = std::process::Command::new("unshare");
            cmd.arg("-rm")
                .arg(&exe)
                .args([
                    "--exact",
                    "ops::sync::tests::bind_mount_child",
                    "--include-ignored",
                    "--nocapture",
                ])
                .env(BIND_ENV, base.path());
            if no_id {
                cmd.env(NO_MNT_ID_ENV, "1");
            }
            let out = cmd.output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && text.contains("1 passed"),
                "no ID: {no_id}\n{text}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    /// The part of `bind_mount_alias_of_a_root_is_refused` in the mount
    /// namespace.
    #[test]
    #[ignore = "bind_mount_alias_of_a_root_is_refused starts it"]
    fn bind_mount_child() {
        // Only the parent test gives the variable.
        let Some(base) = std::env::var_os(BIND_ENV).map(PathBuf::from) else {
            return;
        };
        let t = base.join("t");
        put(&t, "a/keep", "precious");
        put(&t, "other/x", "x");
        let (alias, whole) = (base.join("alias"), base.join("whole"));
        fs::create_dir(&alias).unwrap();
        fs::create_dir(&whole).unwrap();
        let bind = |src: &Path, dst: &Path| {
            let st = std::process::Command::new("mount")
                .arg("--bind")
                .arg(src)
                .arg(dst)
                .status()
                .unwrap();
            assert!(st.success());
        };
        // Issue 77: an unrelated mount with a name that is not UTF-8.
        use std::os::unix::ffi::OsStrExt;
        let odd = base.join(std::ffi::OsStr::from_bytes(b"odd\xff"));
        let empty = base.join("empty");
        fs::create_dir(&odd).unwrap();
        fs::create_dir(&empty).unwrap();
        bind(&empty, &odd);
        let table = fs::read("/proc/self/mountinfo").unwrap();
        assert!(table.windows(4).any(|w| w == b"odd\xff"));
        // Issue 72: mount A at `hx/y`, then B at `hx`. B hides A.
        let hx = base.join("hx");
        fs::create_dir_all(hx.join("y")).unwrap();
        // The path below the hidden mount must exist for `statx`.
        fs::create_dir(t.join("y")).unwrap();
        bind(&empty, &hx.join("y"));
        bind(&t, &hx);
        let table = fs::read("/proc/self/mountinfo").unwrap();
        // Issue 90: without `STATX_MNT_ID`, the visible mount of an
        // ambiguous path is not known. The overlap check then refuses.
        let has_id = mount_id(&base).is_some();
        if has_id {
            assert!(fs_key(&table, &hx.join("y"), mount_id(&hx.join("y"))).is_some());
            assert_eq!(
                fs_key(&table, &hx.join("y"), mount_id(&hx.join("y"))),
                fs_key(&table, &t.join("y"), mount_id(&t.join("y")))
            );
        } else {
            assert_eq!(fs_key(&table, &hx.join("y"), None), None);
        }
        // Review of issue 72: a moved mount keeps its earlier line.
        let (m, p, e2) = (base.join("m"), base.join("p"), base.join("e2"));
        for d in [&m, &p, &e2] {
            fs::create_dir(d).unwrap();
        }
        bind(&e2, &m);
        bind(&t, &p);
        let st = std::process::Command::new("mount")
            .arg("--move")
            .arg(&m)
            .arg(p.join("other"))
            .status()
            .unwrap();
        assert!(st.success());
        let table = fs::read("/proc/self/mountinfo").unwrap();
        assert!(fs_key(&table, &e2.join("x"), mount_id(&e2.join("x"))).is_some());
        assert_eq!(
            fs_key(&table, &p.join("other/x"), mount_id(&p.join("other/x"))),
            fs_key(&table, &e2.join("x"), mount_id(&e2.join("x")))
        );
        bind(&t.join("a"), &alias);
        bind(&t, &whole);
        // Issue 73: an archive in a bind mount alias of the other root.
        zip_with(&t.join("a/x.zip"), "in_zip", b"hello");
        let zip = |p: PathBuf| {
            let vfs = crate::ArchiveVfs::new(Location::local(p));
            Location::new(Arc::new(vfs), "/")
        };
        let local = |p: &PathBuf| Location::local(p);
        let f = fx();
        let cases = [
            // The source is an alias of a descendant of the target.
            (local(&alias), local(&t), Direction::LeftToRight),
            (local(&t), local(&alias), Direction::RightToLeft),
            // The target is an alias of an ancestor of the source.
            (local(&t.join("a")), local(&whole), Direction::LeftToRight),
            (local(&alias), local(&whole), Direction::LeftToRight),
            // The archive is in an alias of a descendant of the target.
            (zip(alias.join("x.zip")), local(&t), Direction::LeftToRight),
            (local(&t), zip(alias.join("x.zip")), Direction::RightToLeft),
            // The target is an alias of the directory of the archive.
            (
                zip(t.join("a/x.zip")),
                local(&alias),
                Direction::LeftToRight,
            ),
            (
                zip(whole.join("a/x.zip")),
                local(&alias),
                Direction::LeftToRight,
            ),
        ];
        for (l, r, dir) in cases {
            let name = format!("{} {}", l.display(), r.display());
            let job = job_for(
                &f,
                l.clone(),
                r.clone(),
                opts(dir, true),
                WalkOptions::default(),
            );
            assert!(
                job.rows.iter().any(|r| r.action != SyncAction::None),
                "{name}"
            );
            let before = snapshot(&t);
            let mut h = H::default();
            let rep = run(&f, &job, &mut h);
            assert!(rep.stopped, "{name}");
            assert_eq!(h.errors.len(), 1, "{name}: {:?}", h.errors);
            assert!(h.errors[0].contains("contains"), "{:?}", h.errors);
            assert_eq!(snapshot(&t), before, "{name}");
        }
        // Issue 88: a move of an older mount over a newer sibling. The
        // table lists the visible mount before the hidden mount.
        let zipped = t.join("a/y/z.zip");
        fs::create_dir_all(zipped.parent().unwrap()).unwrap();
        zip_with(&zipped, "member", b"m");
        let zip_bytes = fs::read(&zipped).unwrap();
        let (stage, e3, x) = (base.join("stage"), base.join("e3"), base.join("x"));
        for d in [&stage, &e3, &x.join("y")] {
            fs::create_dir_all(d).unwrap();
        }
        bind(&t.join("a"), &stage);
        bind(&e3, &x.join("y"));
        let st = std::process::Command::new("mount")
            .arg("--move")
            .arg(&stage)
            .arg(&x)
            .status()
            .unwrap();
        assert!(st.success());
        {
            use std::os::unix::fs::MetadataExt;
            let (m1, m2) = (
                fs::metadata(x.join("y/z.zip")).unwrap(),
                fs::metadata(&zipped).unwrap(),
            );
            assert_eq!((m1.dev(), m1.ino()), (m2.dev(), m2.ino()));
        }
        let table = fs::read("/proc/self/mountinfo").unwrap();
        let key = |p: &Path| fs_key(&table, p, mount_id(p));
        assert!(key(&zipped).is_some());
        if has_id {
            assert_eq!(key(&x.join("y/z.zip")), key(&zipped));
        }
        // Without the mount ID, the visible mount is not known.
        assert_eq!(fs_key(&table, &x.join("y/z.zip"), None), None);
        let job = job_for(
            &f,
            zip(x.join("y/z.zip")),
            Location::local(&t),
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        let before = snapshot(&t);
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(rep.stopped);
        assert_eq!((rep.done, h.errors.len()), (0, 1), "{:?}", h.errors);
        assert_eq!(snapshot(&t), before);
        assert_eq!(fs::read(&zipped).unwrap(), zip_bytes);
        // Issue 89: a mount after the read of the mount table. The old
        // table shows separate roots.
        let r2 = base.join("round2-source");
        fs::create_dir_all(r2.join("y")).unwrap();
        fs::copy(&zipped, r2.join("y/z.zip")).unwrap();
        let job = job_for(
            &f,
            zip(r2.join("y/z.zip")),
            Location::local(&t),
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        let (src, dst) = (t.join("a"), r2.clone());
        AFTER_TABLE.with(|h| {
            *h.borrow_mut() = Some(Box::new(move || {
                let st = std::process::Command::new("mount")
                    .arg("--bind")
                    .arg(&src)
                    .arg(&dst)
                    .status()
                    .unwrap();
                assert!(st.success());
            }))
        });
        let before = snapshot(&t);
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(AFTER_TABLE.with(|h| h.borrow().is_none()), "no hook call");
        assert!(rep.stopped, "{:?}", h.errors);
        assert_eq!((rep.done, h.errors.len()), (0, 1), "{:?}", h.errors);
        assert_eq!(snapshot(&t), before);
        assert_eq!(fs::read(&zipped).unwrap(), zip_bytes);
        // Separate sibling roots below the bind mount stay valid.
        let job = job_for(
            &f,
            Location::local(whole.join("a")),
            Location::local(t.join("other")),
            opts(Direction::LeftToRight, true),
            WalkOptions::default(),
        );
        let mut h = H::default();
        let rep = run(&f, &job, &mut h);
        assert!(!rep.stopped, "{:?}", h.errors);
        assert_eq!(read(&t, "other/keep").as_deref(), Some("precious"));
    }
}
