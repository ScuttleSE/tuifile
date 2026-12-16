//! The VFS transfer: a copy or a move from a VFS into a writable VFS,
//! for example an upload to an SFTP server. The module also has the
//! delete on a writable VFS and the move from a VFS to a local
//! directory.
//!
//! The runner obeys the rules in "Integrity of a remote write" in
//! `docs/PLAN.md`. It writes each file to a temporary file
//! `.tuifile-<random>.part` in the target directory. It compares the
//! sizes, sets the metadata and then renames the temporary file to the
//! final name. It replaces a target only after the user selects
//! "Overwrite". It does not follow links.
//!
//! The runner does not check the free space of the target. A remote VFS
//! has no function that gives the free space.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::runtime::Handle;

use super::copy::temp_path;
use super::extract::{run_extract, vfs_error};
use super::remove::{Stamp, Unlinked, remove_rel};
use super::run::{ConflictChoice, ErrorChoice, Handler, Mode, Progress, Report};
use super::{Control, OpError};
use crate::entry::{Entry, EntryKind};
use crate::location::Location;
use crate::vfs::{DEFAULT_BATCH, VfsError, VfsWriter, make_entry};

/// The size of the read buffer.
const BUFFER: usize = 256 * 1024;

/// A handler that keeps the decisions that apply to all items. Many
/// runners can use the same decisions.
struct Sticky<'a> {
    h: &'a mut dyn Handler,
    skip_errors: bool,
    overwrite: bool,
    skip_conflicts: bool,
}

impl<'a> Sticky<'a> {
    fn new(h: &'a mut dyn Handler) -> Self {
        Self {
            h,
            skip_errors: false,
            overwrite: false,
            skip_conflicts: false,
        }
    }

    fn choose(&mut self, ask: impl FnOnce(&mut dyn Handler) -> ConflictChoice) -> ConflictChoice {
        if self.overwrite {
            return ConflictChoice::Overwrite;
        }
        if self.skip_conflicts {
            return ConflictChoice::Skip;
        }
        let choice = ask(&mut *self.h);
        match choice {
            ConflictChoice::OverwriteAll => self.overwrite = true,
            ConflictChoice::SkipAll => self.skip_conflicts = true,
            _ => {}
        }
        choice
    }
}

impl Handler for Sticky<'_> {
    fn progress(&mut self, progress: &Progress) {
        self.h.progress(progress);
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
        self.choose(|h| h.conflict(src, dst))
    }

    fn conflict_entries(
        &mut self,
        src: &Path,
        src_entry: &Entry,
        dst: &Path,
        dst_entry: &Entry,
    ) -> ConflictChoice {
        self.choose(|h| h.conflict_entries(src, src_entry, dst, dst_entry))
    }
}

/// One entry of a source tree.
struct Item {
    /// The source.
    location: Location,
    /// The path in the target directory, relative.
    rel: PathBuf,
    /// The metadata of the source.
    entry: Entry,
    /// The device and the inode of a local source at the time of the
    /// scan. A move removes the source only when they did not change.
    id: Option<(u64, u64)>,
    /// The [`Stamp`] of a local source that is not a directory, at the
    /// time of the scan. A move removes the source only when it did
    /// not change. An append does not change the device and the inode.
    stamp: Option<Stamp>,
}

/// The device, the inode and the stamp of a local source.
type LocalIds = (Option<(u64, u64)>, Option<Stamp>);

/// The device and the inode of a local source, and its [`Stamp`] when
/// it is not a directory. Both are `None` for other VFS. A directory has
/// no stamp, because a removal of its content changes it. One read
/// gives both values and replaces `entry`. Thus the metadata, the
/// identity and the stamp come from one version of the source. The
/// target of a link comes from a second read. A failed
/// read is an error, thus a move never removes a local file without a
/// stamp.
fn local_ids(location: &Location, entry: &mut Entry) -> Result<LocalIds, OpError> {
    use std::os::unix::fs::MetadataExt;
    if !location.is_local() {
        return Ok((None, None));
    }
    let m = std::fs::symlink_metadata(&location.path).map_err(|e| OpError::Io {
        op: "read",
        path: location.path.clone(),
        source: e,
    })?;
    *entry = make_entry(entry.name().into(), &location.path, &m);
    Ok((
        Some((m.dev(), m.ino())),
        (!m.is_dir()).then(|| Stamp::of(&m)),
    ))
}

/// Read the tree of `src`. Directories come before their content. The
/// function does not follow links.
fn scan_tree(rt: &Handle, src: &Location, ctl: &Control) -> Result<Vec<Item>, OpError> {
    let Some(name) = src.path.file_name() else {
        return Err(OpError::Io {
            op: "use",
            path: src.path.clone(),
            source: std::io::Error::other("the path has no name"),
        });
    };
    let mut entry = rt
        .block_on(src.vfs.metadata(&src.path))
        .map_err(vfs_error("read", &src.path))?;
    let mut items = Vec::new();
    let (id, stamp) = local_ids(src, &mut entry)?;
    let mut stack = vec![Item {
        location: src.clone(),
        rel: PathBuf::from(name),
        id,
        stamp,
        entry,
    }];
    while let Some(item) = stack.pop() {
        if ctl.is_stopped() {
            return Err(OpError::Stopped);
        }
        if item.entry.kind() == EntryKind::Dir {
            let mut rx = item
                .location
                .vfs
                .read_dir(&item.location.path, DEFAULT_BATCH);
            let mut children = Vec::new();
            while let Some(batch) = rx.blocking_recv() {
                children.extend(batch.map_err(vfs_error("read", &item.location.path))?);
            }
            for mut child in children.into_iter().rev() {
                let location = item.location.join(child.name());
                let (id, stamp) = match local_ids(&location, &mut child) {
                    Ok(ids) => ids,
                    // Another program removed the child after `read_dir`.
                    Err(OpError::Io { source, .. })
                        if source.kind() == std::io::ErrorKind::NotFound =>
                    {
                        tracing::debug!("skip a child that disappeared: {:?}", location.path);
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                stack.push(Item {
                    id,
                    stamp,
                    location,
                    rel: item.rel.join(child.name()),
                    entry: child,
                });
            }
        }
        items.push(item);
    }
    Ok(items)
}

/// Give an error when a local source changed after the scan. Thus the
/// job does not install a copy that differs from the source. An unlink
/// of another hard link by the job in `unlinked` is not a change.
fn check_stamp(item: &Item, unlinked: &Unlinked) -> Result<(), OpError> {
    let Some(stamp) = item.stamp else {
        return Ok(());
    };
    let path = &item.location.path;
    let now = std::fs::symlink_metadata(path).map_err(|e| OpError::Io {
        op: "read",
        path: path.clone(),
        source: e,
    })?;
    if !stamp.accepts(&Stamp::of(&now), Some(unlinked)) {
        return Err(OpError::Io {
            op: "read",
            path: path.clone(),
            source: std::io::Error::other("the source changed during the upload"),
        });
    }
    Ok(())
}

/// Compare the size that the job expects with the real size. A
/// different size is an error.
fn check_size(expected: u64, actual: u64, path: &Path) -> Result<(), OpError> {
    if expected == actual {
        Ok(())
    } else {
        Err(OpError::CheckFailed(path.to_path_buf()))
    }
}

/// What to do after an operation.
enum Flow {
    Done,
    Skip,
    Stop,
}

/// The marker of a stopped job.
struct Stop;

struct Runner<'a> {
    rt: &'a Handle,
    ctl: &'a Control,
    h: Sticky<'a>,
    progress: Progress,
    report: Report,
    /// The files with other hard links that the job unlinked.
    unlinked: Unlinked,
}

impl<'a> Runner<'a> {
    fn new(rt: &'a Handle, ctl: &'a Control, h: &'a mut dyn Handler) -> Self {
        Self {
            rt,
            ctl,
            h: Sticky::new(h),
            progress: Progress::default(),
            report: Report::default(),
            unlinked: Unlinked::new(),
        }
    }

    fn block<F: Future>(&self, f: F) -> F::Output {
        self.rt.block_on(f)
    }

    /// Run `op` until it succeeds, the user skips it or the user stops
    /// the job. Return true when the operation is complete.
    fn attempt(
        &mut self,
        mut op: impl FnMut(&mut Self) -> Result<Flow, OpError>,
    ) -> Result<bool, Stop> {
        loop {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let e = match op(self) {
                Ok(Flow::Done) => return Ok(true),
                Ok(Flow::Skip) => {
                    self.report.skipped += 1;
                    return Ok(false);
                }
                Ok(Flow::Stop) | Err(OpError::Stopped) => return Err(Stop),
                Err(e) => e,
            };
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            match self.h.error(&e) {
                ErrorChoice::Retry => {}
                ErrorChoice::Skip | ErrorChoice::SkipAll => {
                    self.report.skipped += 1;
                    return Ok(false);
                }
                ErrorChoice::Stop => return Err(Stop),
            }
        }
    }

    /// Ask the user what to do when the target exists.
    fn decide(&mut self, src: &Path, se: &Entry, dst: &Path, de: &Entry) -> Option<Flow> {
        match self.h.conflict_entries(src, se, dst, de) {
            ConflictChoice::Overwrite | ConflictChoice::OverwriteAll => None,
            ConflictChoice::Skip | ConflictChoice::SkipAll => Some(Flow::Skip),
            ConflictChoice::Stop => Some(Flow::Stop),
        }
    }

    /// Check the target of a file or a link. Return `Ok(overwrite)`, or
    /// the flow when the user does not overwrite.
    fn check_target(&mut self, item: &Item, dst: &Location) -> Result<Result<bool, Flow>, OpError> {
        match self.block(dst.vfs.metadata(&dst.path)) {
            Err(VfsError::NotFound(_)) => Ok(Ok(false)),
            Err(e) => Err(vfs_error("read", &dst.path)(e)),
            // A file cannot replace a directory.
            Ok(de) if de.kind() == EntryKind::Dir => Err(OpError::Exists(dst.path.clone())),
            Ok(de) => Ok(
                match self.decide(&item.location.path, &item.entry, &dst.path, &de) {
                    None => Ok(true),
                    Some(flow) => Err(flow),
                },
            ),
        }
    }

    /// Remove a temporary file of this job. Log an error.
    fn remove_part(&self, dst: &Location, part: &Path) {
        match self.block(dst.vfs.remove_file(part)) {
            Ok(()) | Err(VfsError::NotFound(_)) => {}
            Err(e) => tracing::warn!("cannot remove the temporary file: {e}"),
        }
    }

    /// Rename the temporary file `part` to the target. Replace the
    /// target only when the user selected "Overwrite". Remove `part`
    /// when the rename does not occur.
    fn install(
        &mut self,
        item: &Item,
        part: &Path,
        dst: &Location,
        overwrite: bool,
    ) -> Result<Flow, OpError> {
        let mut result = self.block(dst.vfs.rename(part, &dst.path, overwrite));
        if let Err(VfsError::Exists(_)) = result
            && !overwrite
        {
            // Another program made the target after the check.
            result = match self.block(dst.vfs.metadata(&dst.path)) {
                Ok(de) if de.kind() != EntryKind::Dir => {
                    match self.decide(&item.location.path, &item.entry, &dst.path, &de) {
                        None => self.block(dst.vfs.rename(part, &dst.path, true)),
                        Some(flow) => {
                            self.remove_part(dst, part);
                            return Ok(flow);
                        }
                    }
                }
                _ => Err(VfsError::Exists(dst.path.clone())),
            };
        }
        match result {
            Ok(()) => Ok(Flow::Done),
            Err(e) => {
                self.remove_part(dst, part);
                Err(match e {
                    VfsError::Exists(p) => OpError::Exists(p),
                    e => vfs_error("rename", part)(e),
                })
            }
        }
    }

    fn upload_file(&mut self, item: &Item, dst: &Location) -> Result<Flow, OpError> {
        let overwrite = match self.check_target(item, dst)? {
            Ok(o) => o,
            Err(flow) => return Ok(flow),
        };
        let src = &item.location.path;
        let reader = self
            .block(item.location.vfs.open_read(src))
            .map_err(vfs_error("read", src))?;
        let dir = dst.path.parent().unwrap_or(Path::new("/"));
        let part = temp_path(dir);
        // Remove `part` only after this job made it.
        let writer = self
            .block(dst.vfs.create_new(&part))
            .map_err(vfs_error("write", &dst.path))?;
        let start = self.progress.bytes_done;
        let result = self
            .fill_part(item, reader, writer, dst, &part)
            .and_then(|()| check_stamp(item, &self.unlinked));
        if let Err(e) = result {
            self.progress.bytes_done = start;
            self.remove_part(dst, &part);
            return Err(e);
        }
        let flow = self.install(item, &part, dst, overwrite);
        if !matches!(flow, Ok(Flow::Done)) {
            self.progress.bytes_done = start;
        }
        flow
    }

    /// Write the data to the temporary file, check the size and set the
    /// metadata.
    fn fill_part(
        &mut self,
        item: &Item,
        mut reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>,
        mut writer: Box<dyn VfsWriter>,
        dst: &Location,
        part: &Path,
    ) -> Result<(), OpError> {
        let src = &item.location.path;
        let mut buf = vec![0u8; BUFFER];
        let mut written = 0u64;
        loop {
            if self.ctl.is_stopped() {
                return Err(OpError::Stopped);
            }
            let n = self
                .block(reader.read(&mut buf))
                .map_err(OpError::io("read", src))?;
            if n == 0 {
                break;
            }
            self.block(writer.write_all(&buf[..n]))
                .map_err(OpError::io("write", &dst.path))?;
            // Count only the scanned size. A source that grows fails the
            // size check below, and the progress must not pass the total.
            let size = item.entry.size();
            let before = written.min(size);
            written += n as u64;
            self.progress.bytes_done += written.min(size) - before;
            self.h.progress(&self.progress);
        }
        self.block(writer.finish())
            .map_err(vfs_error("write", &dst.path))?;
        check_size(item.entry.size(), written, src)?;
        let meta = self
            .block(dst.vfs.metadata(part))
            .map_err(vfs_error("read", &dst.path))?;
        check_size(written, meta.size(), &dst.path)?;
        let mtime = item.entry.mtime();
        let mtime = (mtime > UNIX_EPOCH + Duration::from_secs(1)).then_some(mtime);
        let mode = item.entry.mode() & 0o7777;
        let mode = (mode & 0o777 != 0).then_some(mode);
        self.block(dst.vfs.set_metadata(part, mtime, mode))
            .map_err(vfs_error("write", &dst.path))
    }

    fn upload_link(&mut self, item: &Item, dst: &Location) -> Result<Flow, OpError> {
        let Some(target) = item.entry.link_target() else {
            return Err(OpError::Special(item.location.path.clone()));
        };
        let overwrite = match self.check_target(item, dst)? {
            Ok(o) => o,
            Err(flow) => return Ok(flow),
        };
        let dir = dst.path.parent().unwrap_or(Path::new("/"));
        let part = temp_path(dir);
        self.block(dst.vfs.symlink(Path::new(target), &part))
            .map_err(vfs_error("make the link", &dst.path))?;
        self.install(item, &part, dst, overwrite)
    }

    /// Make a directory. A directory that exists is used as it is.
    fn make_dir(&mut self, dst: &Location, made: &mut bool) -> Result<Flow, OpError> {
        match self.block(dst.vfs.create_dir(&dst.path)) {
            Ok(()) => {
                *made = true;
                Ok(Flow::Done)
            }
            Err(e) => match self.block(dst.vfs.metadata(&dst.path)) {
                Ok(de) if de.kind() == EntryKind::Dir => Ok(Flow::Done),
                Ok(_) => Err(OpError::Exists(dst.path.clone())),
                Err(_) => Err(vfs_error("make", &dst.path)(e)),
            },
        }
    }

    /// Refuse a copy of an entry into itself or onto itself.
    ///
    /// Two VFS of the same server with different users can show the
    /// same file. A move between them must not remove the new copy. The
    /// check treats them as one file system when the path is the same.
    ///
    /// Limit: the check cannot find the same file under two different
    /// paths, for example with the chroot of an FTP server, or under two
    /// host names of one server. A move then removes the source only
    /// when its size and time did not change after the scan. The
    /// copy onto the same file does not change them, so this guard
    /// protects only against a change by another program.
    /// `dest_server` is the server of `dest`. The caller reads it
    /// one time for the job.
    fn check_source(
        src: &Location,
        dest: &Location,
        dest_server: Option<&str>,
        dst: &Location,
        mode: Mode,
    ) -> Result<Flow, OpError> {
        if src.vfs.id() != dest.vfs.id() {
            let same_server = mode == Mode::Move
                && dest_server.is_some()
                && src.vfs.server().as_deref() == dest_server;
            if !same_server {
                return Ok(Flow::Done);
            }
        }
        if dst.path == src.path {
            return Err(OpError::SameFile(src.path.clone()));
        }
        if dest.path.starts_with(&src.path) {
            return Err(OpError::IntoItself {
                src: src.path.clone(),
                dst: dest.path.clone(),
            });
        }
        Ok(Flow::Done)
    }

    /// Move a source in one VFS with `rename`. Set `need_copy` when two
    /// directories must merge. A copy merges them.
    fn move_by_rename(
        &mut self,
        src: &Location,
        dst: &Location,
        need_copy: &mut bool,
    ) -> Result<Flow, OpError> {
        match self.block(dst.vfs.rename(&src.path, &dst.path, false)) {
            Ok(()) => Ok(Flow::Done),
            Err(VfsError::Exists(_)) => {
                let se = self
                    .block(src.vfs.metadata(&src.path))
                    .map_err(vfs_error("read", &src.path))?;
                let de = self
                    .block(dst.vfs.metadata(&dst.path))
                    .map_err(vfs_error("read", &dst.path))?;
                if let Some(flow) = self.decide(&src.path, &se, &dst.path, &de) {
                    return Ok(flow);
                }
                if se.kind() == EntryKind::Dir || de.kind() == EntryKind::Dir {
                    *need_copy = true;
                    return Ok(Flow::Done);
                }
                self.block(dst.vfs.rename(&src.path, &dst.path, true))
                    .map_err(vfs_error("move", &src.path))?;
                Ok(Flow::Done)
            }
            Err(e) => Err(vfs_error("move", &src.path)(e)),
        }
    }

    /// Read the source of `item` again after a failed upload. A Retry
    /// thus uploads the current content. The removal of a move then
    /// checks the stamp of the uploaded content.
    fn refresh(&mut self, item: &mut Item) -> Result<(), OpError> {
        let path = &item.location.path;
        let mut entry = self
            .block(item.location.vfs.metadata(path))
            .map_err(vfs_error("read", path))?
            .with_name(item.entry.name());
        let (id, stamp) = local_ids(&item.location, &mut entry)?;
        if entry.kind() != EntryKind::File {
            return Err(OpError::Io {
                op: "read",
                path: path.clone(),
                source: std::io::Error::other("the source is not a file"),
            });
        }
        self.progress.bytes_total =
            self.progress.bytes_total.saturating_sub(item.entry.size()) + entry.size();
        item.entry = entry;
        item.id = id;
        item.stamp = stamp;
        Ok(())
    }

    /// Copy the items of one source tree. Return true when all items are
    /// complete. A Retry of a file reads its source again, thus the
    /// function can change the items.
    fn copy_tree(&mut self, items: &mut [Item], dest: &Location) -> Result<bool, Stop> {
        let mut complete = true;
        let mut skipped: Vec<PathBuf> = Vec::new();
        let mut made_dirs: Vec<usize> = Vec::new();
        for (i, item) in items.iter_mut().enumerate() {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            if skipped.iter().any(|d| item.rel.starts_with(d)) {
                continue;
            }
            self.progress.current = item.location.path.clone();
            self.h.progress(&self.progress);
            let dst = dest.join(&item.rel);
            let ok = match item.entry.kind() {
                EntryKind::Dir => {
                    let mut made = false;
                    let ok = self.attempt(|s| s.make_dir(&dst, &mut made))?;
                    if made {
                        made_dirs.push(i);
                    }
                    if !ok {
                        skipped.push(item.rel.clone());
                    }
                    ok
                }
                EntryKind::Symlink => self.attempt(|s| s.upload_link(item, &dst))?,
                EntryKind::File => {
                    let mut retry = false;
                    let ok = self.attempt(|s| {
                        if std::mem::replace(&mut retry, true) {
                            s.refresh(item)?;
                        }
                        s.upload_file(item, &dst)
                    })?;
                    self.progress.files_done += 1;
                    if !ok {
                        self.progress.bytes_done += item.entry.size();
                    }
                    ok
                }
                _ => self.attempt(|_| Err(OpError::Special(item.location.path.clone())))?,
            };
            if ok {
                self.report.done += 1;
            } else {
                complete = false;
            }
        }
        // Set the time of a directory after its content is complete.
        for &i in made_dirs.iter().rev() {
            let item = &items[i];
            let dst = dest.join(&item.rel);
            let mode = item.entry.mode() & 0o7777;
            let mode = (mode & 0o777 != 0).then_some(mode | 0o700);
            let mtime = Some(item.entry.mtime());
            if let Err(e) = self.block(dst.vfs.set_metadata(&dst.path, mtime, mode)) {
                tracing::warn!("cannot set the metadata of a directory: {e}");
            }
        }
        self.h.progress(&self.progress);
        Ok(complete)
    }

    fn remove_one(&mut self, item: &Item, base: &Path) -> Result<Flow, OpError> {
        let location = &item.location;
        let path = &location.path;
        let dir = item.entry.kind() == EntryKind::Dir;
        if location.is_local() {
            if !dir && item.stamp.is_none() {
                return Err(OpError::Io {
                    op: "remove",
                    path: path.clone(),
                    source: std::io::Error::other(
                        "the state of the source is not known. The program keeps it",
                    ),
                });
            }
            // The removal does not follow a link in the path.
            remove_rel(
                base,
                &item.rel,
                dir,
                item.id,
                item.stamp,
                Some(&mut self.unlinked),
            )?;
        } else {
            if !dir {
                // Another program can change a source after the scan.
                let now = self
                    .block(location.vfs.metadata(path))
                    .map_err(vfs_error("read", path))?;
                if now.size() != item.entry.size() || now.mtime() != item.entry.mtime() {
                    return Err(OpError::Io {
                        op: "remove",
                        path: path.clone(),
                        source: std::io::Error::other(
                            "the source changed after the scan. The program keeps it",
                        ),
                    });
                }
            }
            let result = if dir {
                self.block(location.vfs.remove_dir(path))
            } else {
                self.block(location.vfs.remove_file(path))
            };
            result.map_err(vfs_error("remove", path))?;
        }
        Ok(Flow::Done)
    }

    /// Remove the items of a tree. The content goes before its
    /// directory. A directory stays when an entry in it stays. The
    /// function removes only the items of the scan, thus a new file
    /// stays. Set `count` to show the removal in the progress data.
    fn remove_items(&mut self, items: &[Item], count: bool) -> Result<bool, Stop> {
        let mut kept: Vec<&Path> = Vec::new();
        // The first item is the root of the tree. Its `rel` is its name.
        let base = items
            .first()
            .and_then(|i| i.location.path.parent())
            .unwrap_or(Path::new("/"))
            .to_path_buf();
        for item in items.iter().rev() {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            if count {
                self.progress.current = item.location.path.clone();
                self.h.progress(&self.progress);
            }
            let ok = !kept.iter().any(|k| k.starts_with(&item.rel))
                && self.attempt(|s| s.remove_one(item, &base))?;
            if ok {
                if count {
                    self.report.done += 1;
                }
            } else {
                kept.push(&item.rel);
            }
            if count {
                self.progress.files_done += 1;
            }
        }
        if count {
            self.h.progress(&self.progress);
        }
        Ok(kept.is_empty())
    }

    /// Scan a source tree with the error protocol.
    fn scan(&mut self, src: &Location) -> Result<Option<Vec<Item>>, Stop> {
        let mut items = None;
        self.attempt(|s| {
            items = Some(scan_tree(s.rt, src, s.ctl)?);
            Ok(Flow::Done)
        })?;
        Ok(items)
    }

    fn upload(&mut self, sources: &[Location], dest: &Location, mode: Mode) -> Result<(), Stop> {
        let ok = self.attempt(|s| match s.block(dest.vfs.metadata(&dest.path)) {
            Ok(e) if e.kind() == EntryKind::Dir => Ok(Flow::Done),
            Ok(_) => Err(OpError::Io {
                op: "use",
                path: dest.path.clone(),
                source: std::io::Error::other("the target is not a directory"),
            }),
            Err(e) => Err(vfs_error("open", &dest.path)(e)),
        })?;
        if !ok {
            return Err(Stop);
        }
        let dest_server = dest.vfs.server();
        let mut rest = Vec::new();
        for src in sources {
            let Some(name) = src.path.file_name() else {
                continue;
            };
            let dst = dest.join(name);
            self.progress.current = src.path.clone();
            self.h.progress(&self.progress);
            if !self
                .attempt(|_| Self::check_source(src, dest, dest_server.as_deref(), &dst, mode))?
            {
                continue;
            }
            if mode == Mode::Move && src.vfs.id() == dest.vfs.id() {
                let mut need_copy = false;
                let ok = self.attempt(|s| s.move_by_rename(src, &dst, &mut need_copy))?;
                if need_copy {
                    rest.push(src);
                } else if ok {
                    self.report.done += 1;
                }
            } else {
                rest.push(src);
            }
        }
        let mut trees = Vec::new();
        for src in rest {
            if let Some(items) = self.scan(src)? {
                trees.push(items);
            }
        }
        for item in trees.iter().flatten() {
            if item.entry.kind() == EntryKind::File {
                self.progress.files_total += 1;
                self.progress.bytes_total += item.entry.size();
            }
        }
        self.h.progress(&self.progress);
        for items in &mut trees {
            let complete = self.copy_tree(items, dest)?;
            if mode == Mode::Move && complete {
                self.remove_items(items, false)?;
            }
        }
        Ok(())
    }
}

/// Copy or move `sources` into the directory `dest` of a writable VFS.
///
/// The sources can be in any VFS. The function blocks. Call it in a
/// blocking task of the runtime `rt`. A move in one VFS uses `rename`.
/// Other moves remove a source tree only after the copy of all its
/// entries is complete.
pub fn run_upload(
    rt: &Handle,
    sources: &[Location],
    dest: &Location,
    mode: Mode,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Report {
    let mut r = Runner::new(rt, ctl, h);
    if r.upload(sources, dest, mode).is_err() {
        r.report.stopped = true;
    }
    r.report
}

/// Delete `targets` permanently in a writable VFS. The function does
/// not follow links. A directory stays when the job cannot delete an
/// entry in it.
pub fn run_vfs_delete(
    rt: &Handle,
    targets: &[Location],
    ctl: &Control,
    h: &mut dyn Handler,
) -> Report {
    let mut r = Runner::new(rt, ctl, h);
    let mut trees = Vec::new();
    for t in targets {
        match r.scan(t) {
            Ok(Some(items)) => trees.push(items),
            Ok(None) => {}
            Err(Stop) => {
                r.report.stopped = true;
                return r.report;
            }
        }
    }
    r.progress.files_total = trees.iter().map(Vec::len).sum();
    for items in &trees {
        if r.remove_items(items, true).is_err() {
            r.report.stopped = true;
            break;
        }
    }
    r.report
}

/// Copy or move `sources` from a VFS into the local directory
/// `dest_dir`. The copy uses [`run_extract`]. A move scans each source
/// first. It removes the entries of the scan only when the copy of the
/// source is complete without a skip.
pub fn run_download(
    rt: &Handle,
    sources: &[Location],
    dest_dir: &Path,
    mode: Mode,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Report {
    if mode == Mode::Copy {
        return run_extract(rt, sources, dest_dir, ctl, h);
    }
    let mut r = Runner::new(rt, ctl, h);
    for src in sources {
        let items = match r.scan(src) {
            Ok(Some(items)) => items,
            Ok(None) => continue,
            Err(Stop) => {
                r.report.stopped = true;
                break;
            }
        };
        let copied = run_extract(rt, std::slice::from_ref(src), dest_dir, ctl, &mut r.h);
        r.report.done += copied.done;
        r.report.skipped += copied.skipped;
        if copied.stopped {
            r.report.stopped = true;
            break;
        }
        if copied.skipped == 0 && r.remove_items(&items, false).is_err() {
            r.report.stopped = true;
            break;
        }
    }
    r.report
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::remote::test_server::{SftpOptions, SftpServer};
    use crate::remote::{Prompter, RemoteUrl, SecretKind, SftpConfig, SftpVfs};
    use crate::vfs::{Vfs, VfsResult};
    use async_trait::async_trait;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::pin::Pin;
    use std::sync::Arc;
    use std::task::{Context, Poll};

    struct Accept;

    #[async_trait]
    impl Prompter for Accept {
        async fn confirm_host_key(&self, _: &str, _: u16, _: &str, _: &str) -> bool {
            true
        }
        async fn ask_secret(&self, _: SecretKind, _: &str) -> Option<String> {
            Some("test".into())
        }
    }

    struct Env {
        root: tempfile::TempDir,
        local: tempfile::TempDir,
        _server: SftpServer,
        vfs: Arc<dyn Vfs>,
    }

    impl Env {
        fn remote(&self, path: &str) -> Location {
            Location::new(Arc::clone(&self.vfs), path)
        }
        fn r(&self) -> &Path {
            self.root.path()
        }
        fn l(&self) -> &Path {
            self.local.path()
        }
    }

    async fn env_with(posix: bool) -> Env {
        let root = tempfile::tempdir().unwrap();
        let local = tempfile::tempdir().unwrap();
        let mut opts = SftpOptions::new(root.path());
        opts.posix_rename = posix;
        let server = SftpServer::start(opts).await.unwrap();
        let url =
            RemoteUrl::parse(&format!("sftp://test@127.0.0.1:{}", server.addr.port())).unwrap();
        let mut cfg = SftpConfig::new(url, None);
        cfg.known_hosts = local.path().join("known_hosts");
        cfg.default_keys = Vec::new();
        cfg.use_agent = false;
        cfg.timeout = Duration::from_secs(5);
        let vfs = SftpVfs::connect(cfg, Arc::new(Accept)).await.unwrap();
        // The known_hosts file is not a test file.
        std::fs::remove_file(local.path().join("known_hosts")).ok();
        Env {
            root,
            local,
            _server: server,
            vfs: Arc::new(vfs),
        }
    }

    async fn env() -> Env {
        env_with(true).await
    }

    /// A VFS that only has an identity and a server.
    #[derive(Debug)]
    struct Stub(&'static str, Option<&'static str>);

    #[async_trait]
    impl Vfs for Stub {
        fn id(&self) -> &str {
            self.0
        }
        fn server(&self) -> Option<String> {
            self.1.map(str::to_string)
        }
        fn read_dir(
            &self,
            _: &Path,
            _: usize,
        ) -> tokio::sync::mpsc::Receiver<VfsResult<Vec<Entry>>> {
            tokio::sync::mpsc::channel(1).1
        }
        async fn metadata(&self, p: &Path) -> VfsResult<Entry> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
    }

    #[test]
    fn move_between_two_users_of_one_server_is_the_same_file() {
        let loc = |id, server, path| Location::new(Arc::new(Stub(id, server)), path);
        let check = |a: Location, b: Location, mode| {
            let dst = b.join("f");
            Runner::check_source(&a.join("f"), &b, b.vfs.server().as_deref(), &dst, mode)
        };
        let a = loc("ftp:a", Some("h:21"), "/d");
        // Same server, same directory: the target is the source.
        let same = loc("ftp:b", Some("h:21"), "/d");
        assert!(matches!(
            check(a.clone(), same.clone(), Mode::Move),
            Err(OpError::SameFile(_))
        ));
        // A copy cannot lose data. A move to another directory is fine.
        assert!(check(a.clone(), same, Mode::Copy).is_ok());
        let other_dir = loc("ftp:b", Some("h:21"), "/e");
        assert!(check(a.clone(), other_dir, Mode::Move).is_ok());
        // Another server is another file system.
        let other = loc("ftp:b", Some("h2:21"), "/d");
        assert!(check(a, other, Mode::Move).is_ok());
    }

    #[derive(Default)]
    struct Script {
        conflict: Option<ConflictChoice>,
        error: Option<ErrorChoice>,
        errors: Vec<String>,
        conflicts: usize,
        /// Select Retry for the first error, then the choice in `error`.
        retry_once: bool,
        stop_after_bytes: Option<Control>,
        /// Two files. When the job reaches the second of them, replace
        /// the first with a new file. The order of a read is not known.
        replace_first: Vec<PathBuf>,
        /// Append to the first file of `replace_first`. Do not replace it.
        append: bool,
        seen: Option<PathBuf>,
        /// A file to make longer when the job has copied bytes.
        grow: Option<PathBuf>,
        /// A file to give a new modification time when the job has
        /// copied bytes.
        touch: Option<PathBuf>,
        /// Two files. When the progress shows the second file and the
        /// first file is gone, give the second file a new modification
        /// time. Thus the edit comes after the move of the first file.
        touch_after: Option<(PathBuf, PathBuf)>,
        /// The largest `bytes_done` and the last `bytes_total` of the
        /// progress reports.
        max_done: u64,
        last_done: u64,
        total: u64,
        /// Each report with a known positive total and more bytes done
        /// than the total.
        over: Vec<(u64, u64)>,
    }

    impl Handler for Script {
        fn progress(&mut self, p: &Progress) {
            self.max_done = self.max_done.max(p.bytes_done);
            self.last_done = p.bytes_done;
            self.total = p.bytes_total;
            if p.bytes_total > 0 && p.bytes_done > p.bytes_total {
                self.over.push((p.bytes_done, p.bytes_total));
            }
            if self.replace_first.contains(&p.current) {
                match self.seen.take() {
                    None => self.seen = Some(p.current.clone()),
                    Some(first) if first == p.current => self.seen = Some(first),
                    Some(first) if self.append => {
                        use std::io::Write;
                        let mut f = std::fs::File::options().append(true).open(&first).unwrap();
                        f.write_all(b" edit").unwrap();
                        self.replace_first.clear();
                    }
                    Some(first) => {
                        std::fs::remove_file(&first).unwrap();
                        std::fs::write(&first, "new data").unwrap();
                        self.replace_first.clear();
                    }
                }
            }
            if p.bytes_done > 0
                && let Some(f) = self.grow.take()
            {
                std::fs::write(f, "changed and longer").unwrap();
            }
            if let Some((gone, f)) = &self.touch_after
                && *f == p.current
                && !gone.exists()
            {
                set_time(f, 1_000_000);
                self.touch_after = None;
            }
            if p.bytes_done > 0
                && let Some(f) = self.touch.take()
            {
                set_time(&f, 1_000_000);
            }
            if p.bytes_done > 0
                && let Some(c) = &self.stop_after_bytes
            {
                c.stop();
            }
        }
        fn error(&mut self, e: &OpError) -> ErrorChoice {
            self.errors.push(e.to_string());
            if self.retry_once && self.errors.len() == 1 {
                return ErrorChoice::Retry;
            }
            self.error.unwrap_or(ErrorChoice::Stop)
        }
        fn conflict(&mut self, _: &Path, _: &Path) -> ConflictChoice {
            self.conflicts += 1;
            self.conflict.unwrap_or(ConflictChoice::Stop)
        }
    }

    async fn upload(
        sources: Vec<Location>,
        dest: Location,
        mode: Mode,
        mut s: Script,
        ctl: Control,
    ) -> (Report, Script) {
        let rt = Handle::current();
        tokio::task::spawn_blocking(move || {
            let r = run_upload(&rt, &sources, &dest, mode, &ctl, &mut s);
            (r, s)
        })
        .await
        .unwrap()
    }

    async fn up(sources: Vec<Location>, dest: Location, mode: Mode, s: Script) -> (Report, Script) {
        upload(sources, dest, mode, s, Control::new()).await
    }

    /// The names of the temporary files of the job under `dir`.
    fn temp_files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            if e.file_name().to_string_lossy().starts_with(".tuifile-") {
                out.push(e.path());
            }
            if e.file_type().unwrap().is_dir() {
                out.extend(temp_files(&e.path()));
            }
        }
        out
    }

    fn set_time(p: &Path, secs: u64) {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    fn read(p: impl AsRef<Path>) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn size_check() {
        assert!(check_size(5, 5, Path::new("/a")).is_ok());
        assert!(matches!(
            check_size(5, 4, Path::new("/a")),
            Err(OpError::CheckFailed(_))
        ));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_tree_with_metadata() {
        let e = env().await;
        let src = e.l().join("tree");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), "alpha").unwrap();
        std::fs::write(src.join("sub/b.bin"), vec![7u8; 600 * 1024]).unwrap();
        std::fs::set_permissions(src.join("a.txt"), std::fs::Permissions::from_mode(0o640))
            .unwrap();
        set_time(&src.join("a.txt"), 1_500_000_000);
        symlink("a.txt", src.join("lnk")).unwrap();
        let t = std::fs::File::open(&src).unwrap();
        t.set_modified(UNIX_EPOCH + Duration::from_secs(1_400_000_000))
            .unwrap();
        let (r, s) = up(
            vec![Location::local(&src)],
            e.remote("/"),
            Mode::Copy,
            Script::default(),
        )
        .await;
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert!(!r.stopped);
        assert_eq!(r.done, 5);
        let dst = e.r().join("tree");
        assert_eq!(read(dst.join("a.txt")), "alpha");
        assert_eq!(
            std::fs::read(dst.join("sub/b.bin")).unwrap(),
            vec![7u8; 600 * 1024]
        );
        let m = std::fs::metadata(dst.join("a.txt")).unwrap();
        assert_eq!(m.mode() & 0o777, 0o640);
        assert_eq!(m.mtime(), 1_500_000_000);
        assert_eq!(
            std::fs::read_link(dst.join("lnk")).unwrap(),
            Path::new("a.txt")
        );
        assert_eq!(std::fs::metadata(&dst).unwrap().mtime(), 1_400_000_000);
        assert!(temp_files(e.r()).is_empty());
        // The source does not change.
        assert_eq!(read(src.join("a.txt")), "alpha");
    }

    async fn conflict_case(posix: bool, choice: ConflictChoice, expect: &str) {
        let e = env_with(posix).await;
        std::fs::write(e.l().join("f"), "new").unwrap();
        std::fs::write(e.r().join("f"), "old").unwrap();
        let s = Script {
            conflict: Some(choice),
            ..Script::default()
        };
        let (r, s) = up(
            vec![Location::local(e.l().join("f"))],
            e.remote("/"),
            Mode::Copy,
            s,
        )
        .await;
        assert_eq!(s.conflicts, 1);
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert!(!r.stopped);
        assert_eq!(read(e.r().join("f")), expect);
        assert!(temp_files(e.r()).is_empty());
        let names: Vec<_> = std::fs::read_dir(e.r()).unwrap().collect();
        assert_eq!(names.len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn conflict_skip_keeps_the_old_target() {
        conflict_case(true, ConflictChoice::Skip, "old").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn conflict_overwrite_gives_the_new_content() {
        conflict_case(true, ConflictChoice::Overwrite, "new").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn overwrite_without_posix_rename() {
        conflict_case(false, ConflictChoice::Overwrite, "new").await;
        conflict_case(false, ConflictChoice::Skip, "old").await;
    }

    /// A source with a wrong size or a read error.
    #[derive(Debug)]
    struct Bad {
        claim: u64,
        data: Vec<u8>,
        fail: bool,
    }

    struct BadReader {
        data: Vec<u8>,
        pos: usize,
        fail: bool,
    }

    impl tokio::io::AsyncRead for BadReader {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            if self.pos < self.data.len() {
                let n = buf.remaining().min(self.data.len() - self.pos);
                let pos = self.pos;
                buf.put_slice(&self.data[pos..pos + n]);
                self.pos += n;
                Poll::Ready(Ok(()))
            } else if self.fail {
                Poll::Ready(Err(std::io::Error::other("injected error")))
            } else {
                Poll::Ready(Ok(()))
            }
        }
    }

    #[async_trait]
    impl Vfs for Bad {
        fn id(&self) -> &str {
            "bad"
        }
        fn read_dir(
            &self,
            _: &Path,
            _: usize,
        ) -> tokio::sync::mpsc::Receiver<VfsResult<Vec<Entry>>> {
            tokio::sync::mpsc::channel(1).1
        }
        async fn metadata(&self, path: &Path) -> VfsResult<Entry> {
            let name = path.file_name().unwrap().to_os_string();
            Ok(Entry::new(name, EntryKind::File, self.claim, 1, 0, 0o644))
        }
        async fn open_read(
            &self,
            _: &Path,
        ) -> VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            Ok(Box::new(BadReader {
                data: self.data.clone(),
                pos: 0,
                fail: self.fail,
            }))
        }
    }

    async fn bad_case(bad: Bad) -> (Report, Script, Env) {
        let e = env().await;
        let src = Location::new(Arc::new(bad), "/x");
        let s = Script {
            error: Some(ErrorChoice::Skip),
            ..Script::default()
        };
        let (r, s) = up(vec![src], e.remote("/"), Mode::Copy, s).await;
        assert_eq!(r.skipped, 1);
        assert!(!e.r().join("x").exists());
        assert!(temp_files(e.r()).is_empty());
        (r, s, e)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn read_error_removes_the_temporary_file() {
        let (_, s, _e) = bad_case(Bad {
            claim: 400_000,
            data: vec![1; 300_000],
            fail: true,
        })
        .await;
        assert!(s.errors[0].contains("injected"), "{:?}", s.errors);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn size_mismatch_is_an_error() {
        let (_, s, _e) = bad_case(Bad {
            claim: 10,
            data: vec![1; 5],
            fail: false,
        })
        .await;
        assert!(s.errors[0].contains("not equal"), "{:?}", s.errors);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stop_removes_the_temporary_file() {
        let e = env().await;
        std::fs::write(e.l().join("big"), vec![3u8; 4 * 1024 * 1024]).unwrap();
        std::fs::write(e.r().join("big"), "old").unwrap();
        let ctl = Control::new();
        let s = Script {
            conflict: Some(ConflictChoice::Overwrite),
            stop_after_bytes: Some(ctl.clone()),
            ..Script::default()
        };
        let (r, _) = upload(
            vec![Location::local(e.l().join("big"))],
            e.remote("/"),
            Mode::Move,
            s,
            ctl,
        )
        .await;
        assert!(r.stopped);
        assert!(temp_files(e.r()).is_empty());
        assert_eq!(read(e.r().join("big")), "old");
        assert!(e.l().join("big").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_move_keeps_a_source_replaced_after_its_copy() {
        let e = env().await;
        let d = e.l().join("d");
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("a"), "alpha").unwrap();
        std::fs::write(d.join("b"), "beta").unwrap();
        let s = Script {
            error: Some(ErrorChoice::Skip),
            replace_first: vec![d.join("a"), d.join("b")],
            ..Script::default()
        };
        let (r, s) = up(vec![Location::local(&d)], e.remote("/"), Mode::Move, s).await;
        assert!(!r.stopped, "{:?}", s.errors);
        assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
        assert!(s.errors[0].contains("changed"), "{:?}", s.errors);
        let (a, b) = (
            std::fs::read_to_string(d.join("a")).ok(),
            std::fs::read_to_string(d.join("b")).ok(),
        );
        assert!(
            (a.as_deref(), b.as_deref()) == (Some("new data"), None)
                || (a.as_deref(), b.as_deref()) == (None, Some("new data")),
            "{a:?} {b:?}"
        );
        assert_eq!(read(e.r().join("d/a")), "alpha");
        assert_eq!(read(e.r().join("d/b")), "beta");
    }

    // Issue 26: an append keeps the device and the inode of the source.
    #[tokio::test(flavor = "multi_thread")]
    async fn upload_move_keeps_a_source_appended_after_its_copy() {
        let e = env().await;
        let d = e.l().join("d");
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("a"), "alpha").unwrap();
        std::fs::write(d.join("b"), "beta").unwrap();
        let s = Script {
            error: Some(ErrorChoice::Skip),
            replace_first: vec![d.join("a"), d.join("b")],
            append: true,
            ..Script::default()
        };
        let (r, s) = up(vec![Location::local(&d)], e.remote("/"), Mode::Move, s).await;
        assert!(!r.stopped, "{:?}", s.errors);
        assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
        assert!(s.errors[0].contains("changed"), "{:?}", s.errors);
        let (a, b) = (
            std::fs::read_to_string(d.join("a")).ok(),
            std::fs::read_to_string(d.join("b")).ok(),
        );
        assert!(
            (a.as_deref(), b.as_deref()) == (Some("alpha edit"), None)
                || (a.as_deref(), b.as_deref()) == (None, Some("beta edit")),
            "{a:?} {b:?}"
        );
        assert_eq!(read(e.r().join("d/a")), "alpha");
        assert_eq!(read(e.r().join("d/b")), "beta");

        // A change during the upload of the file: the job does not
        // install the copy and keeps the source.
        let f = e.l().join("f");
        std::fs::write(&f, "first").unwrap();
        let s = Script {
            error: Some(ErrorChoice::Skip),
            touch: Some(f.clone()),
            ..Script::default()
        };
        let (_, s) = up(vec![Location::local(&f)], e.remote("/"), Mode::Move, s).await;
        assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
        assert!(s.errors[0].contains("changed"), "{:?}", s.errors);
        assert_eq!(read(&f), "first");
        assert!(!e.r().join("f").exists());
        assert!(temp_files(e.r()).is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_move_removes_two_hard_links_of_one_file() {
        let e = env().await;
        let d = e.l().join("d");
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("a"), "alpha").unwrap();
        std::fs::hard_link(d.join("a"), d.join("b")).unwrap();
        let (r, s) = up(
            vec![Location::local(&d)],
            e.remote("/"),
            Mode::Move,
            Script::default(),
        )
        .await;
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert!(!r.stopped);
        assert!(!d.exists());
        assert_eq!(read(e.r().join("d/a")), "alpha");
        assert_eq!(read(e.r().join("d/b")), "alpha");
    }

    // Issue 70: a local file without a stamp stays after its upload.
    #[tokio::test(flavor = "multi_thread")]
    async fn upload_move_keeps_a_local_file_without_a_stamp() {
        let e = env().await;
        let f = e.l().join("f");
        let d = e.l().join("d");
        std::fs::create_dir(&d).unwrap();
        std::fs::write(&f, "original").unwrap();
        std::fs::write(d.join("x"), "original").unwrap();
        // A failed read of the metadata gives an error in the scan.
        let gone = Location::local(e.l().join("gone"));
        let mut entry = Entry::new(
            std::ffi::OsStr::new("gone"),
            EntryKind::File,
            0,
            0,
            0,
            0o644,
        );
        assert!(local_ids(&gone, &mut entry).is_err());
        let rt = Handle::current();
        let dest = e.remote("/");
        let (srcs, errors) = tokio::task::spawn_blocking(move || {
            let ctl = Control::new();
            let mut s = Script {
                error: Some(ErrorChoice::Skip),
                ..Script::default()
            };
            let mut srcs = Vec::new();
            for src in [Location::local(&f), Location::local(&d)] {
                let mut items = scan_tree(&rt, &src, &ctl).unwrap();
                // Simulate a scan that did not get a stamp.
                for i in &mut items {
                    i.stamp = None;
                }
                let mut r = Runner::new(&rt, &ctl, &mut s);
                assert!(matches!(r.copy_tree(&mut items, &dest), Ok(true)));
                srcs.push(items);
            }
            for p in [f.clone(), d.join("x")] {
                use std::io::Write;
                let mut h = std::fs::File::options().append(true).open(p).unwrap();
                h.write_all(b" edit").unwrap();
            }
            for items in &srcs {
                let mut r = Runner::new(&rt, &ctl, &mut s);
                assert!(matches!(r.remove_items(items, false), Ok(false)));
            }
            ((f, d), s.errors)
        })
        .await
        .unwrap();
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert_eq!(read(&srcs.0), "original edit");
        assert_eq!(read(srcs.1.join("x")), "original edit");
    }

    // Issue 69: two selected hard links of one file.
    #[tokio::test(flavor = "multi_thread")]
    async fn upload_move_of_two_selected_hard_links() {
        let e = env().await;
        let l = e.l();
        std::fs::write(l.join("a"), "original").unwrap();
        std::fs::hard_link(l.join("a"), l.join("b")).unwrap();
        std::fs::create_dir_all(l.join("da")).unwrap();
        std::fs::create_dir_all(l.join("db")).unwrap();
        std::fs::write(l.join("da/x"), "dirs").unwrap();
        std::fs::hard_link(l.join("da/x"), l.join("db/y")).unwrap();
        for names in [["a", "b"], ["da", "db"]] {
            let srcs = names.iter().map(|n| Location::local(l.join(n))).collect();
            let (r, s) = up(srcs, e.remote("/"), Mode::Move, Script::default()).await;
            assert!(s.errors.is_empty(), "{names:?} {:?}", s.errors);
            assert!(!r.stopped);
            for n in names {
                assert!(!l.join(n).exists(), "{n}");
            }
        }
        assert_eq!(read(e.r().join("a")), "original");
        assert_eq!(read(e.r().join("b")), "original");
        assert_eq!(read(e.r().join("da/x")), "dirs");
        assert_eq!(read(e.r().join("db/y")), "dirs");

        // An edit through the second name after the first move stays.
        std::fs::write(l.join("c"), "same").unwrap();
        std::fs::hard_link(l.join("c"), l.join("d")).unwrap();
        let s = Script {
            error: Some(ErrorChoice::Skip),
            touch_after: Some((l.join("c"), l.join("d"))),
            ..Script::default()
        };
        let srcs = vec![Location::local(l.join("c")), Location::local(l.join("d"))];
        let (_, s) = up(srcs, e.remote("/"), Mode::Move, s).await;
        assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
        assert!(s.errors[0].contains("changed"), "{:?}", s.errors);
        assert!(!l.join("c").exists());
        assert_eq!(read(l.join("d")), "same");
        assert!(!e.r().join("d").exists());
        assert!(temp_files(e.r()).is_empty());
    }

    #[test]
    fn local_removal_does_not_follow_a_link_in_the_path() {
        let d = tempfile::tempdir().unwrap();
        let (base, out) = (d.path().join("base"), d.path().join("out"));
        std::fs::create_dir_all(base.join("m")).unwrap();
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("f"), "keep").unwrap();
        // Another program replaced the directory `m/s` with a link.
        symlink(&out, base.join("m/s")).unwrap();
        assert!(remove_rel(&base, Path::new("m/s/f"), false, None, None, None).is_err());
        assert_eq!(read(out.join("f")), "keep");
        // The link itself is removed as a file.
        remove_rel(&base, Path::new("m/s"), false, None, None, None).unwrap();
        assert!(std::fs::symlink_metadata(base.join("m/s")).is_err());
        remove_rel(&base, Path::new("m"), true, None, None, None).unwrap();
        assert!(!base.join("m").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn move_removes_the_source_after_the_copy() {
        let e = env().await;
        let src = e.l().join("m");
        std::fs::create_dir_all(src.join("d")).unwrap();
        std::fs::write(src.join("d/f"), "x").unwrap();
        symlink("/", src.join("root-link")).unwrap();
        let (r, s) = up(
            vec![Location::local(&src)],
            e.remote("/"),
            Mode::Move,
            Script::default(),
        )
        .await;
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert!(!r.stopped);
        assert!(!src.exists());
        assert_eq!(read(e.r().join("m/d/f")), "x");
        assert_eq!(
            std::fs::read_link(e.r().join("m/root-link")).unwrap(),
            Path::new("/")
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn move_keeps_the_source_when_a_child_is_skipped() {
        let e = env().await;
        let src = e.l().join("m");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a"), "new a").unwrap();
        std::fs::write(src.join("b"), "new b").unwrap();
        std::fs::create_dir(e.r().join("m")).unwrap();
        std::fs::write(e.r().join("m/a"), "old a").unwrap();
        let s = Script {
            conflict: Some(ConflictChoice::Skip),
            ..Script::default()
        };
        let (r, _) = up(vec![Location::local(&src)], e.remote("/"), Mode::Move, s).await;
        assert_eq!(r.skipped, 1);
        assert_eq!(read(src.join("a")), "new a");
        assert_eq!(read(src.join("b")), "new b");
        assert_eq!(read(e.r().join("m/a")), "old a");
        assert_eq!(read(e.r().join("m/b")), "new b");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn delete_does_not_follow_links() {
        let e = env().await;
        let r = e.r();
        std::fs::create_dir_all(r.join("keep")).unwrap();
        std::fs::write(r.join("keep/f"), "x").unwrap();
        std::fs::create_dir_all(r.join("d/e")).unwrap();
        std::fs::write(r.join("d/e/g"), "y").unwrap();
        symlink("../keep", r.join("d/to-keep")).unwrap();
        symlink("keep", r.join("ldir")).unwrap();
        let rt = Handle::current();
        let targets = vec![e.remote("/d"), e.remote("/ldir")];
        let report = tokio::task::spawn_blocking(move || {
            let mut s = Script::default();
            run_vfs_delete(&rt, &targets, &Control::new(), &mut s)
        })
        .await
        .unwrap();
        assert_eq!(report.done, 5);
        assert!(!r.join("d").exists());
        assert!(std::fs::symlink_metadata(r.join("ldir")).is_err());
        assert_eq!(read(r.join("keep/f")), "x");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn copy_into_itself_is_refused() {
        let e = env().await;
        std::fs::create_dir_all(e.r().join("a/b")).unwrap();
        let s = Script {
            error: Some(ErrorChoice::Skip),
            ..Script::default()
        };
        let (r, s) = up(vec![e.remote("/a")], e.remote("/a/b"), Mode::Copy, s).await;
        assert_eq!(r.skipped, 1);
        assert!(s.errors[0].contains("into itself"), "{:?}", s.errors);
        assert!(!e.r().join("a/b/a").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn copy_and_move_on_one_server() {
        let e = env().await;
        std::fs::create_dir_all(e.r().join("a/s")).unwrap();
        std::fs::create_dir(e.r().join("b")).unwrap();
        std::fs::write(e.r().join("a/s/f"), "data").unwrap();
        let (r, s) = up(
            vec![e.remote("/a/s")],
            e.remote("/b"),
            Mode::Copy,
            Script::default(),
        )
        .await;
        assert!(s.errors.is_empty() && !r.stopped, "{:?}", s.errors);
        assert_eq!(read(e.r().join("b/s/f")), "data");
        assert_eq!(read(e.r().join("a/s/f")), "data");
        std::fs::create_dir(e.r().join("c")).unwrap();
        let (r, s) = up(
            vec![e.remote("/a/s")],
            e.remote("/c"),
            Mode::Move,
            Script::default(),
        )
        .await;
        assert!(s.errors.is_empty() && !r.stopped, "{:?}", s.errors);
        assert_eq!(r.done, 1);
        assert_eq!(read(e.r().join("c/s/f")), "data");
        assert!(!e.r().join("a/s").exists());
        assert!(temp_files(e.r()).is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn download_move_removes_the_source_only_after_success() {
        let e = env().await;
        std::fs::create_dir_all(e.r().join("t/sub")).unwrap();
        std::fs::write(e.r().join("t/sub/f"), "f").unwrap();
        std::fs::write(e.r().join("u"), "new").unwrap();
        std::fs::write(e.l().join("u"), "old").unwrap();
        let rt = Handle::current();
        let sources = vec![e.remote("/t"), e.remote("/u")];
        let dest = e.l().to_path_buf();
        let (report, s) = tokio::task::spawn_blocking(move || {
            let mut s = Script {
                conflict: Some(ConflictChoice::Skip),
                ..Script::default()
            };
            let r = run_download(&rt, &sources, &dest, Mode::Move, &Control::new(), &mut s);
            (r, s)
        })
        .await
        .unwrap();
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(report.skipped, 1);
        assert_eq!(read(e.l().join("t/sub/f")), "f");
        assert!(!e.r().join("t").exists());
        // The skipped file stays on both sides.
        assert_eq!(read(e.l().join("u")), "old");
        assert_eq!(read(e.r().join("u")), "new");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn download_move_keeps_a_source_that_changed_after_the_scan() {
        let e = env().await;
        std::fs::write(e.r().join("a"), "data").unwrap();
        let rt = Handle::current();
        let sources = vec![e.remote("/a")];
        let dest = e.l().to_path_buf();
        let grow = e.r().join("a");
        let (_, s) = tokio::task::spawn_blocking(move || {
            let mut s = Script {
                grow: Some(grow),
                ..Script::default()
            };
            let r = run_download(&rt, &sources, &dest, Mode::Move, &Control::new(), &mut s);
            (r, s)
        })
        .await
        .unwrap();
        assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
        assert_eq!(read(e.r().join("a")), "changed and longer");
        assert!(e.l().join("a").exists());
    }

    /// A local VFS that adds one entry to each directory list. The entry
    /// has the name `ghost`. Thus a child disappears between `read_dir`
    /// and the read of its metadata.
    #[derive(Debug)]
    struct Ghost(&'static str);

    #[async_trait]
    impl Vfs for Ghost {
        fn id(&self) -> &str {
            "ghost"
        }
        fn is_local(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            path: &Path,
            batch: usize,
        ) -> tokio::sync::mpsc::Receiver<VfsResult<Vec<Entry>>> {
            let mut inner = crate::vfs::LocalVfs.read_dir(path, batch);
            let (tx, rx) = tokio::sync::mpsc::channel(4);
            let ghost = self.0;
            tokio::spawn(async move {
                while let Some(b) = inner.recv().await {
                    let _ = tx.send(b).await;
                }
                let e = Entry::new(std::ffi::OsStr::new(ghost), EntryKind::File, 1, 0, 0, 0o644);
                let _ = tx.send(Ok(vec![e])).await;
            });
            rx
        }
        async fn metadata(&self, p: &Path) -> VfsResult<Entry> {
            crate::vfs::LocalVfs.metadata(p).await
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            crate::vfs::LocalVfs.open_read(p).await
        }
    }

    // Issue 71: a child that disappears during the scan.
    #[tokio::test(flavor = "multi_thread")]
    async fn upload_move_skips_a_child_that_disappears_during_the_scan() {
        let e = env().await;
        let d = e.l().join("d");
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("a"), "alpha").unwrap();
        std::fs::write(d.join("sub/b"), "beta").unwrap();
        let src = Location::new(Arc::new(Ghost("ghost")), &d);
        let (r, s) = up(vec![src], e.remote("/"), Mode::Move, Script::default()).await;
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert!(!r.stopped);
        assert_eq!(read(e.r().join("d/a")), "alpha");
        assert_eq!(read(e.r().join("d/sub/b")), "beta");
        assert!(!e.r().join("d/ghost").exists());
        assert!(!d.exists());

        // Another read error still stops the scan of the tree. The path
        // of the child goes through a file, thus the error is ENOTDIR.
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("a"), "alpha").unwrap();
        let src = Location::new(Arc::new(Ghost("a/x")), &d);
        let s = Script {
            error: Some(ErrorChoice::Skip),
            ..Script::default()
        };
        let (_, s) = up(vec![src], e.remote("/new"), Mode::Move, s).await;
        assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
        assert_eq!(read(d.join("a")), "alpha");
    }

    // Issue 67: a Retry uploads the changed source.
    #[tokio::test(flavor = "multi_thread")]
    async fn retry_uploads_a_changed_source() {
        let e = env().await;
        let f = e.l().join("f");
        std::fs::write(&f, "first").unwrap();
        let s = Script {
            retry_once: true,
            error: Some(ErrorChoice::Skip),
            grow: Some(f.clone()),
            ..Script::default()
        };
        let (r, s) = up(vec![Location::local(&f)], e.remote("/"), Mode::Move, s).await;
        assert!(!r.stopped);
        assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
        assert_eq!(read(e.r().join("f")), "changed and longer");
        assert!(!f.exists());
        assert!(temp_files(e.r()).is_empty());

        // The removal uses the stamp of the uploaded content. A change
        // after the upload keeps the source.
        let d = e.l().join("d");
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("x"), "first").unwrap();
        let rt = Handle::current();
        let dest = e.remote("/");
        let x = d.join("x");
        let errors = tokio::task::spawn_blocking(move || {
            let ctl = Control::new();
            let mut s = Script {
                retry_once: true,
                error: Some(ErrorChoice::Skip),
                grow: Some(x.clone()),
                ..Script::default()
            };
            let src = Location::local(&d);
            let mut items = scan_tree(&rt, &src, &ctl).unwrap();
            let mut r = Runner::new(&rt, &ctl, &mut s);
            assert!(matches!(r.copy_tree(&mut items, &dest), Ok(true)));
            use std::io::Write;
            let mut h = std::fs::File::options().append(true).open(&x).unwrap();
            h.write_all(b" edit").unwrap();
            let mut r = Runner::new(&rt, &ctl, &mut s);
            assert!(matches!(r.remove_items(&items, false), Ok(false)));
            s.errors
        })
        .await
        .unwrap();
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert_eq!(read(e.r().join("d/x")), "changed and longer");
        assert_eq!(read(e.l().join("d/x")), "changed and longer edit");
    }

    // Issue 92: the progress stays within the total when the source
    // grows during the read. Test Retry and Skip separately.
    #[tokio::test(flavor = "multi_thread")]
    async fn progress_stays_within_the_total_when_the_source_grows() {
        for retry in [true, false] {
            let e = env().await;
            let f = e.l().join("f");
            std::fs::write(&f, "first").unwrap();
            let s = Script {
                retry_once: retry,
                error: Some(ErrorChoice::Skip),
                grow: Some(f.clone()),
                ..Script::default()
            };
            let (r, s) = up(vec![Location::local(&f)], e.remote("/"), Mode::Move, s).await;
            assert!(!r.stopped, "{:?}", s.errors);
            assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
            assert!(s.over.is_empty(), "retry {retry}: {:?}", s.over);
            if retry {
                assert_eq!(read(e.r().join("f")), "changed and longer");
                assert!(!f.exists());
                assert_eq!((s.last_done, s.total), (18, 18));
            } else {
                assert!(!e.r().join("f").exists());
                assert_eq!(read(&f), "changed and longer");
                assert_eq!((s.last_done, s.total), (5, 5));
            }
            assert!(temp_files(e.r()).is_empty());
        }
    }

    /// A local VFS that replaces the file `path` with the file `with`
    /// after the second read of the metadata of `path`. The read gives
    /// the metadata of the old file.
    #[derive(Debug)]
    struct Swap {
        path: PathBuf,
        with: PathBuf,
        reads: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl Vfs for Swap {
        fn id(&self) -> &str {
            "swap"
        }
        fn is_local(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            p: &Path,
            batch: usize,
        ) -> tokio::sync::mpsc::Receiver<VfsResult<Vec<Entry>>> {
            crate::vfs::LocalVfs.read_dir(p, batch)
        }
        async fn metadata(&self, p: &Path) -> VfsResult<Entry> {
            let r = crate::vfs::LocalVfs.metadata(p).await;
            if p == self.path && self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                std::fs::rename(&self.with, &self.path).unwrap();
            }
            r
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            crate::vfs::LocalVfs.open_read(p).await
        }
    }

    // Issue 83: a Retry uses one read for the metadata and the stamp.
    #[tokio::test(flavor = "multi_thread")]
    async fn retry_uses_one_read_for_the_metadata_and_the_stamp() {
        let e = env().await;
        let f = e.l().join("f");
        let with = e.l().join("with");
        std::fs::write(&f, "first").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(&with, "replacement-123456").unwrap();
        std::fs::set_permissions(&with, std::fs::Permissions::from_mode(0o600)).unwrap();
        let vfs = Swap {
            path: f.clone(),
            with,
            reads: Default::default(),
        };
        let s = Script {
            retry_once: true,
            error: Some(ErrorChoice::Skip),
            grow: Some(f.clone()),
            ..Script::default()
        };
        let src = Location::new(Arc::new(vfs), &f);
        let (r, s) = up(vec![src], e.remote("/"), Mode::Move, s).await;
        assert!(!r.stopped, "{:?}", s.errors);
        assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
        assert_eq!((r.done, r.skipped), (1, 0), "{:?}", s.errors);
        let target = e.r().join("f");
        assert_eq!(read(&target), "replacement-123456");
        let mode = std::fs::metadata(&target).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(!f.exists());
        assert!(temp_files(e.r()).is_empty());
    }

    /// A VFS that gives the calls to `inner`, but a rename always fails.
    #[derive(Debug)]
    struct NoRename(Arc<dyn Vfs>);

    #[async_trait]
    impl Vfs for NoRename {
        fn id(&self) -> &str {
            self.0.id()
        }
        fn server(&self) -> Option<String> {
            self.0.server()
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(
            &self,
            p: &Path,
            batch: usize,
        ) -> tokio::sync::mpsc::Receiver<VfsResult<Vec<Entry>>> {
            self.0.read_dir(p, batch)
        }
        async fn metadata(&self, p: &Path) -> VfsResult<Entry> {
            self.0.metadata(p).await
        }
        async fn open_read(
            &self,
            p: &Path,
        ) -> VfsResult<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
            self.0.open_read(p).await
        }
        async fn remove_file(&self, p: &Path) -> VfsResult<()> {
            self.0.remove_file(p).await
        }
        async fn rename(&self, from: &Path, _: &Path, _: bool) -> VfsResult<()> {
            Err(VfsError::Io {
                path: from.to_path_buf(),
                source: std::io::Error::other("rename refused"),
            })
        }
        async fn create_new(&self, p: &Path) -> VfsResult<Box<dyn VfsWriter>> {
            self.0.create_new(p).await
        }
        async fn set_metadata(
            &self,
            p: &Path,
            mtime: Option<std::time::SystemTime>,
            mode: Option<u32>,
        ) -> VfsResult<()> {
            self.0.set_metadata(p, mtime, mode).await
        }
    }

    // Issue 81: a failed rename does not count the bytes of a file again.
    #[tokio::test(flavor = "multi_thread")]
    async fn failed_rename_counts_the_bytes_one_time() {
        let e = env().await;
        let f = e.l().join("f");
        std::fs::write(&f, "12345").unwrap();
        let s = Script {
            retry_once: true,
            error: Some(ErrorChoice::Skip),
            ..Script::default()
        };
        let dest = Location::new(Arc::new(NoRename(Arc::clone(&e.vfs))), "/");
        let (r, s) = up(vec![Location::local(&f)], dest, Mode::Move, s).await;
        assert!(!r.stopped);
        assert_eq!(s.errors.len(), 2, "{:?}", s.errors);
        assert_eq!((r.done, r.skipped), (0, 1));
        assert_eq!(s.total, 5);
        assert!(s.max_done <= s.total, "{} > {}", s.max_done, s.total);
        assert_eq!(s.last_done, 5);
        assert!(f.exists());
        assert!(!e.r().join("f").exists());
        assert!(temp_files(e.r()).is_empty());
    }
}
