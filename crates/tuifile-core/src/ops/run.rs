//! The runner of a transfer: a copy or a move of many entries.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::{CWD, RenameFlags};
use rustix::io::Errno;

use super::copy::{Keep, copy_file, copy_symlink, finish_dir, sync_dir};
use super::mask::NameMask;
use super::plan::{
    ItemKind, Plan, ScanOptions, check_targets, scan_dir_into, scan_with, target_name,
};
use super::remove::{Stamp, Unlinked, remove_rel};
use super::{Control, OpError};

/// The type of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Copy the sources. The sources do not change.
    Copy,
    /// Move the sources. Remove each source only after its copy is complete.
    Move,
}

/// The options of a transfer.
#[derive(Debug, Clone)]
pub struct Options {
    /// Copy or move.
    pub mode: Mode,
    /// Compare the BLAKE3 hashes of the source and the target of each file.
    pub check_content: bool,
    /// The options of the copy dialog.
    pub copy: CopyOptions,
}

impl Options {
    /// The options for `mode` without a check and with the default
    /// copy options.
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            check_content: false,
            copy: CopyOptions::default(),
        }
    }
}

/// The options that the user selects in the copy and the move dialog.
///
/// The default is the behavior without options: keep all metadata, copy
/// a link as a link and keep the names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyOptions {
    /// The metadata to keep. A move with `rename` keeps all metadata.
    pub keep: Keep,
    /// Copy the entry that a link points to. Only a copy uses it. A move
    /// moves the link.
    pub follow_links: bool,
    /// The mask for the names of the entries that the user selected.
    pub mask: Option<NameMask>,
}

/// The decision of the user after an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorChoice {
    /// Do the operation again.
    Retry,
    /// Do not do this operation. Continue with the next item.
    Skip,
    /// Skip this item and all items with an error after it.
    SkipAll,
    /// Stop the job.
    Stop,
}

/// The decision of the user when a target exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    /// Replace the target.
    Overwrite,
    /// Replace this target and all other targets that exist.
    OverwriteAll,
    /// Keep the target. Do not copy this item.
    Skip,
    /// Keep this target and all other targets that exist.
    SkipAll,
    /// Stop the job.
    Stop,
}

/// The progress of a transfer.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    /// The number of bytes that are copied.
    pub bytes_done: u64,
    /// The number of bytes to copy.
    pub bytes_total: u64,
    /// The number of files that are complete.
    pub files_done: usize,
    /// The number of files to copy.
    pub files_total: usize,
    /// The source of the current item.
    pub current: PathBuf,
}

/// The interface between the runner and the user.
///
/// `error` and `conflict` can block until the user makes a decision.
pub trait Handler {
    /// Receive new progress data.
    fn progress(&mut self, progress: &Progress);
    /// Ask the user for a decision after an error.
    fn error(&mut self, error: &OpError) -> ErrorChoice;
    /// Ask the user for a decision when the target `dst` exists.
    fn conflict(&mut self, src: &Path, dst: &Path) -> ConflictChoice;
    /// Ask the user for a decision when the target `dst` exists. The
    /// runner gives the metadata, because the paths can be on a server.
    fn conflict_entries(
        &mut self,
        src: &Path,
        _src_entry: &crate::entry::Entry,
        dst: &Path,
        _dst_entry: &crate::entry::Entry,
    ) -> ConflictChoice {
        self.conflict(src, dst)
    }
    /// Ask the user whether to delete `path`, because it changed after
    /// the tree walk of a sync. `walked` is the entry at the time of the
    /// tree walk. `now` is the entry now. "Overwrite" means "Delete".
    /// The default asks [`Handler::conflict_entries`].
    fn delete_changed(
        &mut self,
        path: &Path,
        walked: &crate::entry::Entry,
        now: &crate::entry::Entry,
    ) -> ConflictChoice {
        self.conflict_entries(path, walked, path, now)
    }
    /// Ask the user whether to delete after a copy failed or the user
    /// skipped it. Only the sync job asks. `true` means "Delete anyway".
    /// `false` means "Stop". The default answer is `false`.
    fn confirm_delete(&mut self, _problems: usize) -> bool {
        false
    }
}

/// The result of a job.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// The number of files, links and directories that are complete.
    pub done: usize,
    /// The number of items that the job skipped.
    pub skipped: usize,
    /// True when the user stopped the job.
    pub stopped: bool,
    /// The entries that have a temporary name at the end of the job. Only
    /// the multi-rename sets them. Show each path to the user.
    pub left: Vec<PathBuf>,
    /// The indices of the files that a compare found as different or
    /// could not read. Only the compare job sets them.
    pub differ: Vec<usize>,
    /// The indices of the files that a compare could not read. These
    /// indices are also in `differ`. Only the compare job sets them.
    pub errored: Vec<usize>,
    /// The number of files that a compare could not read.
    pub errors: usize,
}

/// The number of free bytes for a normal user in the file system of `path`.
pub fn free_space(path: &Path) -> io::Result<u64> {
    let s = rustix::fs::statvfs(path)?;
    Ok(s.f_bavail.saturating_mul(s.f_frsize))
}

/// The state of the decisions that apply to all items.
#[derive(Default)]
struct Policy {
    skip_errors: bool,
    overwrite: bool,
    skip_conflicts: bool,
}

/// What to do after an error.
enum Next {
    Retry,
    Skip,
    Stop,
}

struct Runner<'a> {
    opts: Options,
    ctl: &'a Control,
    h: &'a mut dyn Handler,
    policy: Policy,
    progress: Progress,
    report: Report,
    /// The files with other hard links that the job unlinked.
    unlinked: Unlinked,
}

impl Runner<'_> {
    /// True when the copy follows links. A move never follows links.
    fn follow_links(&self) -> bool {
        self.opts.copy.follow_links && self.opts.mode == Mode::Copy
    }

    fn keep(&self) -> Keep {
        self.opts.copy.keep
    }

    fn on_error(&mut self, e: &OpError) -> Next {
        if matches!(e, OpError::Stopped) || self.ctl.is_stopped() {
            return Next::Stop;
        }
        if self.policy.skip_errors {
            return Next::Skip;
        }
        match self.h.error(e) {
            ErrorChoice::Retry => Next::Retry,
            ErrorChoice::Skip => Next::Skip,
            ErrorChoice::SkipAll => {
                self.policy.skip_errors = true;
                Next::Skip
            }
            ErrorChoice::Stop => Next::Stop,
        }
    }

    /// Ask what to do when `dst` exists. `Some(true)` is overwrite.
    fn on_conflict(&mut self, src: &Path, dst: &Path) -> Result<bool, Next> {
        if self.policy.overwrite {
            return Ok(true);
        }
        if self.policy.skip_conflicts {
            return Err(Next::Skip);
        }
        match self.h.conflict(src, dst) {
            ConflictChoice::Overwrite => Ok(true),
            ConflictChoice::OverwriteAll => {
                self.policy.overwrite = true;
                Ok(true)
            }
            ConflictChoice::Skip => Err(Next::Skip),
            ConflictChoice::SkipAll => {
                self.policy.skip_conflicts = true;
                Err(Next::Skip)
            }
            ConflictChoice::Stop => Err(Next::Stop),
        }
    }

    /// Run `op` until it succeeds, the user skips it or the user stops the job.
    ///
    /// `op` gets `replace`. An [`OpError::Exists`] asks for a conflict
    /// decision. Return true when the operation is complete.
    fn attempt(
        &mut self,
        src: &Path,
        dst: &Path,
        mut op: impl FnMut(&mut Self, bool) -> Result<(), OpError>,
    ) -> Result<bool, Stop> {
        let mut replace = false;
        loop {
            let e = match op(self, replace) {
                Ok(()) => return Ok(true),
                Err(e) => e,
            };
            let next = match e {
                OpError::Exists(_) if !replace => match self.on_conflict(src, dst) {
                    Ok(r) => {
                        replace = r;
                        Next::Retry
                    }
                    Err(n) => n,
                },
                e => self.on_error(&e),
            };
            match next {
                Next::Retry => {}
                Next::Skip => {
                    self.report.skipped += 1;
                    return Ok(false);
                }
                Next::Stop => return Err(Stop),
            }
        }
    }
}

/// The marker of a stopped job.
struct Stop;

/// A source to remove after its copy (move only).
struct Removal {
    /// The parent of the source that the user selected.
    base: PathBuf,
    /// The source.
    path: PathBuf,
    /// The device and the inode at the time of the scan.
    id: Option<(u64, u64)>,
    /// The state of a regular file at the time of its copy.
    stamp: Option<Stamp>,
}

/// One open directory of the plan.
struct Frame {
    src: PathBuf,
    dst: PathBuf,
    /// The parent of the source that the user selected.
    base: PathBuf,
    /// The device and the inode of `src` at the time of the scan.
    id: Option<(u64, u64)>,
    /// The job does not copy the entries of this directory.
    skipped: bool,
    /// All entries of the directory are complete.
    complete: bool,
    /// The sources to remove after the `fsync` of `dst` (move only).
    remove: Vec<Removal>,
}

/// Copy or move `sources` into the directory `dest_dir`.
///
/// The function blocks. It obeys the rules in "Integrity of files" in
/// `docs/PLAN.md`. A move in one file system uses `rename`. Other moves
/// copy each file, check it, call `fsync` on the target directory and
/// then remove the source. The job does not remove a source directory
/// when it skipped an entry in it.
pub fn run_transfer(
    sources: &[PathBuf],
    dest_dir: &Path,
    opts: Options,
    ctl: &Control,
    handler: &mut dyn Handler,
) -> Report {
    transfer_with(sources, dest_dir, opts, ctl, handler, true)
}

/// Do the same work as [`run_transfer`], but do not use `rename` for a
/// move. Each move goes through the copy. The tests use this function to
/// check the copy path in one file system.
#[doc(hidden)]
pub fn run_transfer_by_copy(
    sources: &[PathBuf],
    dest_dir: &Path,
    opts: Options,
    ctl: &Control,
    handler: &mut dyn Handler,
) -> Report {
    transfer_with(sources, dest_dir, opts, ctl, handler, false)
}

fn transfer_with(
    sources: &[PathBuf],
    dest_dir: &Path,
    opts: Options,
    ctl: &Control,
    handler: &mut dyn Handler,
    rename: bool,
) -> Report {
    let mut r = Runner {
        opts,
        ctl,
        h: handler,
        policy: Policy::default(),
        progress: Progress::default(),
        report: Report::default(),
        unlinked: Unlinked::new(),
    };
    if transfer(&mut r, sources, dest_dir, rename).is_err() {
        r.report.stopped = true;
    }
    r.report
}

fn transfer(
    r: &mut Runner<'_>,
    sources: &[PathBuf],
    dest_dir: &Path,
    rename: bool,
) -> Result<(), Stop> {
    loop {
        match fs::metadata(dest_dir) {
            Ok(m) if m.is_dir() => break,
            Ok(_) => {
                let e = io::Error::other("the target is not a directory");
                match r.on_error(&OpError::io("use", dest_dir)(e)) {
                    Next::Retry => {}
                    _ => return Err(Stop),
                }
            }
            Err(e) => match r.on_error(&OpError::io("open", dest_dir)(e)) {
                Next::Retry => {}
                _ => return Err(Stop),
            },
        }
    }
    let mask = r.opts.copy.mask.clone();
    let is_move = r.opts.mode == Mode::Move;
    loop {
        match check_targets(sources, dest_dir, mask.as_ref(), is_move) {
            Ok(()) => break,
            Err(e) => match r.on_error(&e) {
                Next::Retry => {}
                _ => return Err(Stop),
            },
        }
    }
    let sources = if r.opts.mode == Mode::Move && rename {
        move_by_rename(r, sources, dest_dir)?
    } else {
        sources.to_vec()
    };
    if sources.is_empty() {
        return Ok(());
    }

    let mut plan = Plan::default();
    for src in &sources {
        loop {
            let opts = ScanOptions {
                follow_links: r.follow_links(),
                mask: mask.as_ref(),
            };
            match scan_with(std::slice::from_ref(src), dest_dir, opts, r.ctl) {
                Ok(p) => {
                    plan.bytes += p.bytes;
                    plan.files += p.files;
                    plan.items.extend(p.items);
                    break;
                }
                Err(e) => match r.on_error(&e) {
                    Next::Retry => {}
                    Next::Skip => {
                        r.report.skipped += 1;
                        break;
                    }
                    Next::Stop => return Err(Stop),
                },
            }
        }
    }
    r.progress.bytes_total = plan.bytes;
    r.progress.files_total = plan.files;
    r.h.progress(&r.progress);

    check_space(r, dest_dir, plan.bytes)?;
    run_plan(r, plan, dest_dir)
}

fn check_space(r: &mut Runner<'_>, dest_dir: &Path, needed: u64) -> Result<(), Stop> {
    loop {
        let free = match free_space(dest_dir) {
            Ok(f) => f,
            // The check is not possible. The writes show the error.
            Err(_) => return Ok(()),
        };
        if needed <= free {
            return Ok(());
        }
        // A skip continues the job without the check, for example for a
        // file system with reflinks or compression.
        match r.on_error(&OpError::NoSpace { needed, free }) {
            Next::Retry => {}
            Next::Skip => return Ok(()),
            Next::Stop => return Err(Stop),
        }
    }
}

/// Move each source with `rename` when possible. Return the sources that
/// need a copy: sources on a different file system and directories that
/// must merge into an existing directory.
fn move_by_rename(
    r: &mut Runner<'_>,
    sources: &[PathBuf],
    dest_dir: &Path,
) -> Result<Vec<PathBuf>, Stop> {
    let mut rest = Vec::new();
    let mut moved = false;
    let mask: Option<NameMask> = r.opts.copy.mask.clone();
    for src in sources {
        // `check_targets` checked each name before.
        let Ok(name) = target_name(src, mask.as_ref()) else {
            continue;
        };
        let dst = dest_dir.join(name);
        match rename_one(r, src, &dst, dest_dir, false)? {
            Renamed::Done => moved = true,
            Renamed::NeedCopy => rest.push(src.clone()),
            Renamed::Skipped => {}
        }
    }
    if moved {
        let _ = sync_dir(dest_dir);
    }
    Ok(rest)
}

/// The result of [`rename_one`].
enum Renamed {
    Done,
    Skipped,
    NeedCopy,
}

/// Move `src` to `dst` with `rename`.
///
/// When `dst` is a directory on the same device as the source directory,
/// an overwrite merges the two directories with `rename` of each entry.
/// It does not copy data. `nested` is true for an entry in a merge. Such
/// an entry cannot go to the copy path, thus it gives an error.
fn rename_one(
    r: &mut Runner<'_>,
    src: &Path,
    dst: &Path,
    dest_dir: &Path,
    nested: bool,
) -> Result<Renamed, Stop> {
    r.progress.current = src.to_path_buf();
    r.h.progress(&r.progress);
    let mut need_copy = false;
    let mut merge = false;
    let done = r.attempt(src, dst, |r, replace| {
        if r.ctl.is_stopped() {
            return Err(OpError::Stopped);
        }
        let meta = fs::symlink_metadata(src).map_err(OpError::io("read", src))?;
        if meta.is_dir() && super::plan::is_inside(dest_dir, src) {
            return Err(OpError::IntoItself {
                src: src.to_path_buf(),
                dst: dest_dir.to_path_buf(),
            });
        }
        if let Ok(t) = fs::symlink_metadata(dst) {
            if (t.dev(), t.ino()) == (meta.dev(), meta.ino()) {
                // In a merge, the parents are different directories. Thus
                // `dst` is a hard link of the file, and it keeps the data.
                if nested && !meta.is_dir() {
                    if !replace {
                        return Err(OpError::Exists(dst.to_path_buf()));
                    }
                    // Check again just before the removal. Another program
                    // can change `dst` after the first check.
                    let now = fs::symlink_metadata(dst).map_err(OpError::io("read", dst))?;
                    if (now.dev(), now.ino()) != (meta.dev(), meta.ino()) {
                        return Err(OpError::Exists(dst.to_path_buf()));
                    }
                    return fs::remove_file(src).map_err(OpError::io("remove", src));
                }
                return Err(OpError::SameFile(src.to_path_buf()));
            }
            // In a merge, the user already accepted the merge of the parent.
            // Thus a merge of a subdirectory does not ask again.
            if (replace || nested) && t.is_dir() && meta.is_dir() && t.dev() == meta.dev() {
                merge = true;
                return Ok(());
            }
            if replace && (t.is_dir() || meta.is_dir()) {
                if nested {
                    return Err(OpError::TypeConflict(src.to_path_buf()));
                }
                // `rename` cannot merge directories. A copy merges them.
                need_copy = true;
                return Ok(());
            }
        }
        let flags = if replace {
            RenameFlags::empty()
        } else {
            RenameFlags::NOREPLACE
        };
        match rustix::fs::renameat_with(CWD, src, CWD, dst, flags) {
            Ok(()) => Ok(()),
            Err(Errno::XDEV) if !nested => {
                need_copy = true;
                Ok(())
            }
            Err(Errno::EXIST) => Err(OpError::Exists(dst.to_path_buf())),
            Err(Errno::INVAL | Errno::NOSYS) if !replace => super::copy::rename_fallback(src, dst),
            Err(e) => Err(OpError::io("move", src)(e)),
        }
    })?;
    if need_copy {
        return Ok(Renamed::NeedCopy);
    }
    if !done {
        return Ok(Renamed::Skipped);
    }
    if merge && !merge_dir(r, src, dst)? {
        return Ok(Renamed::Skipped);
    }
    // In a merge, `merge_dir` calls `fsync` one time for each directory.
    // The report counts only the items that the user selected.
    if !nested {
        r.report.done += 1;
        if let Some(parent) = src.parent() {
            let _ = sync_dir(parent);
        }
    }
    Ok(Renamed::Done)
}

/// Move each entry of the directory `src` into the directory `dst` with
/// `rename`. Remove `src` when it is empty. Return true when all entries
/// moved.
fn merge_dir(r: &mut Runner<'_>, src: &Path, dst: &Path) -> Result<bool, Stop> {
    let mut names = Vec::new();
    let read = r.attempt(src, dst, |_, _| {
        names = fs::read_dir(src)
            .and_then(|d| d.map(|e| e.map(|e| e.file_name())).collect())
            .map_err(OpError::io("read", src))?;
        Ok(())
    })?;
    if !read {
        return Ok(false);
    }
    names.sort();
    let mut complete = true;
    for name in names {
        let child = src.join(&name);
        let target = dst.join(&name);
        if !matches!(rename_one(r, &child, &target, dst, true)?, Renamed::Done) {
            complete = false;
        }
    }
    let _ = sync_dir(dst);
    let _ = sync_dir(src);
    if !complete {
        return Ok(false);
    }
    // `remove_dir` removes only an empty directory. An entry that another
    // program adds keeps the directory.
    r.attempt(src, dst, |_, _| {
        fs::remove_dir(src).map_err(OpError::io("remove", src))
    })
}

fn run_plan(r: &mut Runner<'_>, mut plan: Plan, dest_dir: &Path) -> Result<(), Stop> {
    let is_move = r.opts.mode == Mode::Move;
    let mut stack = vec![Frame {
        src: PathBuf::new(),
        dst: dest_dir.to_path_buf(),
        base: PathBuf::new(),
        id: None,
        skipped: false,
        complete: true,
        remove: Vec::new(),
    }];
    let mut base = PathBuf::new();
    let mut i = 0;
    while i < plan.items.len() {
        if r.ctl.is_stopped() {
            return Err(Stop);
        }
        let item = &plan.items[i];
        let (src, dst, kind, size, id) = (
            item.src.clone(),
            item.dst.clone(),
            item.kind,
            item.size,
            item.id,
        );
        if item.top && kind != ItemKind::DirEnd {
            base = parent_of(&src).to_path_buf();
        }
        let parent_skipped = stack.last().is_some_and(|f| f.skipped);
        r.progress.current = src.clone();
        r.h.progress(&r.progress);

        match kind {
            ItemKind::Dir => {
                let ok = !parent_skipped
                    && r.attempt(&src, &dst, |_, _| match fs::create_dir(&dst) {
                        Ok(()) => Ok(()),
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                            match fs::symlink_metadata(&dst) {
                                // The directory merges into the existing directory.
                                Ok(m) if m.is_dir() => Ok(()),
                                _ => Err(OpError::io("make", &dst)(e)),
                            }
                        }
                        Err(e) => Err(OpError::io("make", &dst)(e)),
                    })?;
                stack.push(Frame {
                    src,
                    dst,
                    base: base.clone(),
                    id,
                    skipped: !ok,
                    complete: ok,
                    remove: Vec::new(),
                });
            }
            ItemKind::DirEnd => {
                let Some(frame) = stack.pop() else {
                    break;
                };
                let ok = !frame.skipped && finish_frame(r, &frame, is_move, dest_dir)?;
                if ok {
                    r.report.done += 1;
                }
                if (!ok || !frame.complete)
                    && let Some(p) = stack.last_mut()
                {
                    p.complete = false;
                }
            }
            ItemKind::Unreadable if !parent_skipped => {
                let err = plan.items[i].error.take().map_or_else(
                    || OpError::io("read", &src)(io::Error::other("read error")),
                    |e| OpError::io("read", &src)(e),
                );
                let mut e = err;
                loop {
                    match r.on_error(&e) {
                        Next::Retry => {
                            let mut sub = Plan::default();
                            match scan_dir_into(&mut sub, &src, &dst, r.follow_links(), r.ctl) {
                                Ok(()) => {}
                                Err(OpError::Stopped) => return Err(Stop),
                                Err(e2) => {
                                    e = e2;
                                    continue;
                                }
                            }
                            if let Some(ItemKind::Unreadable) = sub.items.first().map(|x| x.kind) {
                                if let Some(io) = sub.items[0].error.take() {
                                    e = OpError::io("read", &src)(io);
                                }
                                continue;
                            }
                            r.progress.bytes_total += sub.bytes;
                            r.progress.files_total += sub.files;
                            plan.items.splice(i + 1..i + 1, sub.items);
                            break;
                        }
                        Next::Skip => {
                            r.report.skipped += 1;
                            if let Some(f) = stack.last_mut() {
                                f.complete = false;
                            }
                            break;
                        }
                        Next::Stop => return Err(Stop),
                    }
                }
            }
            _ if parent_skipped => {
                r.report.skipped += 1;
                if matches!(
                    kind,
                    ItemKind::File | ItemKind::Symlink | ItemKind::Special | ItemKind::Loop
                ) {
                    r.progress.bytes_done += size;
                    r.progress.files_done += 1;
                }
            }
            ItemKind::File
            | ItemKind::Symlink
            | ItemKind::Special
            | ItemKind::Unreadable
            | ItemKind::Loop => {
                let start = r.progress.bytes_done;
                let check = r.opts.check_content;
                let keep = r.keep();
                let mut stamp = None;
                let ok = r.attempt(&src, &dst, |r, replace| {
                    r.progress.bytes_done = start;
                    stamp = None;
                    match kind {
                        ItemKind::File => {
                            let mut last = std::time::Instant::now();
                            let ctl = r.ctl;
                            let progress = &mut r.progress;
                            let h = &mut *r.h;
                            stamp = Some(copy_file(
                                &src,
                                &dst,
                                replace,
                                check,
                                keep,
                                ctl,
                                &mut |n| {
                                    progress.bytes_done += n;
                                    if last.elapsed().as_millis() >= 50 {
                                        last = std::time::Instant::now();
                                        h.progress(progress);
                                    }
                                },
                            )?);
                            Ok(())
                        }
                        ItemKind::Symlink => copy_symlink(&src, &dst, replace, keep),
                        ItemKind::Loop => Err(OpError::LinkLoop(src.clone())),
                        _ => Err(OpError::Special(src.clone())),
                    }
                })?;
                r.progress.bytes_done = start + size;
                r.progress.files_done += 1;
                if let Some(f) = stack.last_mut() {
                    if ok {
                        r.report.done += 1;
                        if is_move {
                            f.remove.push(Removal {
                                base: base.clone(),
                                path: src,
                                id,
                                stamp,
                            });
                        }
                    } else {
                        f.complete = false;
                    }
                }
            }
        }
        i += 1;
    }
    r.h.progress(&r.progress);
    // The root frame: the files that the user selected directly.
    if let Some(root) = stack.pop()
        && is_move
        && !root.remove.is_empty()
    {
        // Remove nothing when the names of the new files are not on the disk.
        if sync_attempt(r, dest_dir)? {
            remove_sources(r, &root.remove)?;
        }
    }
    Ok(())
}

fn sync_attempt(r: &mut Runner<'_>, dir: &Path) -> Result<bool, Stop> {
    r.attempt(dir, dir, |_, _| sync_dir(dir))
}

/// Copy the metadata of a directory. For a move, remove the sources in it.
/// Return false when the user skipped an operation.
fn finish_frame(
    r: &mut Runner<'_>,
    frame: &Frame,
    is_move: bool,
    dest_dir: &Path,
) -> Result<bool, Stop> {
    let keep = r.keep();
    if !r.attempt(&frame.src, &frame.dst, |_, _| {
        finish_dir(&frame.src, &frame.dst, keep)
    })? {
        return Ok(false);
    }
    if !is_move {
        return Ok(true);
    }
    // The names of the new directories must be on the disk before the
    // sources go. Each directory from the parent of `frame.dst` up to
    // `dest_dir` can be new.
    let mut dir = frame.dst.parent();
    while let Some(d) = dir {
        if !sync_attempt(r, d)? {
            return Ok(false);
        }
        if d == dest_dir || !d.starts_with(dest_dir) {
            break;
        }
        dir = d.parent();
    }
    if !remove_sources(r, &frame.remove)? || !frame.complete {
        return Ok(false);
    }
    r.attempt(&frame.src, &frame.src, |_, _| {
        remove_source(&frame.base, &frame.src, true, frame.id, None, None)
    })
}

fn remove_sources(r: &mut Runner<'_>, list: &[Removal]) -> Result<bool, Stop> {
    let mut all = true;
    for x in list {
        all &= r.attempt(&x.path, &x.path, |r, _| {
            remove_source(
                &x.base,
                &x.path,
                false,
                x.id,
                x.stamp,
                Some(&mut r.unlinked),
            )
        })?;
    }
    Ok(all)
}

fn parent_of(p: &Path) -> &Path {
    match p.parent() {
        Some(x) if !x.as_os_str().is_empty() => x,
        _ => Path::new("."),
    }
}

/// Remove the source `path` of a move. The function does not follow a
/// link in the part of `path` below `base`. It does not remove an entry
/// that another program put at the path after the scan.
fn remove_source(
    base: &Path,
    path: &Path,
    dir: bool,
    id: Option<(u64, u64)>,
    stamp: Option<Stamp>,
    unlinked: Option<&mut Unlinked>,
) -> Result<(), OpError> {
    match path.strip_prefix(base) {
        Ok(rel) if !rel.as_os_str().is_empty() => remove_rel(base, rel, dir, id, stamp, unlinked),
        _ => {
            let parent = parent_of(path);
            let rel = path.strip_prefix(parent).unwrap_or(path);
            remove_rel(parent, rel, dir, id, stamp, unlinked)
        }
    }
}
